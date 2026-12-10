//! Following a space's agent session: the bytes of its files where its tool
//! keeps them, copied unread, from where the client asks and then as the
//! tool appends them, and the earlier ranges of a file a client reads; or
//! the events the daemon parses of them, a file's earlier events by page,
//! and the bodies the events name.
pub mod bodies;
mod events;
pub mod feeds;
mod pages;
mod reading;
#[cfg(test)]
mod rollouts;

use crate::Spaces;
use crate::daemon::Daemon;
use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context as _, Result};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::{
    protocol::{self, Body, ErrorCode, Response},
    scope_tokens::ScopeToken,
    space_names::SpaceSelector,
    transcripts::{self, Environments, FollowStart, FollowedSession, ReadTo, SessionBytes, Store},
};
use tokio::net::{
    UnixStream,
    unix::{OwnedReadHalf, OwnedWriteHalf},
};

use crate::{
    frames::{self, OperationGuard},
    refusal::{Reason, Refusal},
};
use reading::{read_on, read_range};

const POLL: Duration = Duration::from_millis(500);

pub struct Following {
    /// A named session stays the one followed. Without one, the follow goes
    /// on in each new session the space's agents report.
    named: bool,
    source: SessionSource,
    reads: Reads,
}

/// A session the space's agents reported, and where its tool keeps its
/// files.
#[derive(Clone)]
struct SessionSource {
    session: FollowedSession,
    store: &'static dyn Store,
    environments: Arc<Environments>,
}

/// Where a follow read each file to, and where it starts one it has not
/// read.
pub struct Reads {
    read: HashMap<PathBuf, ReadTo>,
    tail: Option<u64>,
}

impl Reads {
    pub fn new(start: FollowStart) -> Self {
        Self {
            read: start.from.into_iter().collect(),
            tail: start.tail,
        }
    }
}

impl Spaces {
    /// Without `session`, the space's current one. `start` says where the
    /// follow starts each file.
    pub async fn session_to_follow(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        session: Option<AgentSessionId>,
        start: FollowStart,
    ) -> Result<Following> {
        let named = session.is_some();
        let source = self.session_source(daemon, selector, session).await?;
        Ok(Following {
            named,
            source,
            reads: Reads::new(start),
        })
    }

    /// The bytes of `file`, a file of `session` of the space, in `range`,
    /// at most a frame's worth.
    pub async fn read_session_file(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        session: AgentSessionId,
        file: PathBuf,
        range: Range<u64>,
    ) -> Result<SessionBytes> {
        let source = self.session_source(daemon, selector, Some(session)).await?;
        let path = file_path(&source, &file).await?;
        let offset = range.start;
        let reading = tokio::task::spawn_blocking(move || read_range(&path, range));
        let read = reading.await.context("read a session file")?;
        let (size, bytes) = read.with_context(|| format!("read {}", file.display()))?;
        Ok(SessionBytes::new(file, offset, size, &bytes))
    }

    /// Without `session`, the space's current one. Refuses a session the
    /// space's agents never reported, so a client reads no other session's
    /// files.
    async fn session_source(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        session: Option<AgentSessionId>,
    ) -> Result<SessionSource> {
        let space = self.space(selector).await?.id;
        let sessions = self
            .space_sessions(daemon, &SpaceSelector::id(&space))
            .await?;
        let reported = match &session {
            Some(id) => sessions.sessions.iter().find(|r| &r.session == id),
            None => sessions.sessions.first(),
        };
        let Some(reported) = reported.cloned() else {
            let message = match session {
                Some(id) => format!("no agent of space {selector} reported a session {id}"),
                None => format!("no agent of space {selector} reported a session yet"),
            };
            return Err(Refusal::new(Reason::NotFound, message).into());
        };
        let integration = (sessions.integrations.get(&reported.agent).copied())
            .unwrap_or(shoal_protocol::integrations::IntegrationKind::None);
        let Some(store) = transcripts::store(integration) else {
            let message = format!(
                "Shoal does not know where agent {} keeps its sessions' files",
                reported.agent
            );
            return Err(Refusal::new(Reason::NotFound, message).into());
        };
        let environments = Environments::of_space(
            (&self.paths, &space),
            &sessions.environments,
            self.config.inherited(),
        );
        Ok(SessionSource {
            session: FollowedSession {
                session: reported,
                integration,
                space,
            },
            store,
            environments: Arc::new(environments),
        })
    }

    /// Sends the session, then its files' bytes as they grow. Stops when the
    /// client hangs up, the scope token `scope` stops acting for a caller,
    /// the files cannot be read, or a daemon restart closes the follow. It
    /// reads nothing more once the token stops acting, so a client that
    /// paused reading gets no byte read after that.
    pub async fn follow_session(
        &self,
        daemon: &dyn Daemon,
        stream: UnixStream,
        id: u64,
        (following, scope): (Following, Option<ScopeToken>),
        startup: OperationGuard,
    ) -> Result<()> {
        let (mut reader, writer) = stream.into_split();
        let mut client = Client {
            daemon,
            writer,
            id,
            scope,
        };
        drop(startup);
        let followed = self
            .keep_following(daemon, &mut client, &mut reader, following)
            .await;
        client.end(followed).await
    }

    /// Runs until the client hangs up, which `reader` tells.
    async fn keep_following(
        &self,
        daemon: &dyn Daemon,
        client: &mut Client<'_>,
        reader: &mut OwnedReadHalf,
        mut following: Following,
    ) -> Result<()> {
        client
            .send(Body::FollowedSession(following.source.session.clone()))
            .await?;
        loop {
            client.ensure_scoped().await?;
            if let Some(next) = self.next_following(daemon, &following).await? {
                following = next;
                client
                    .send(Body::FollowedSession(following.source.session.clone()))
                    .await?;
            }
            send_gained(client, &mut following).await?;
            tokio::select! {
                () = tokio::time::sleep(POLL) => {}
                () = frames::hangup(reader) => return Ok(()),
            }
        }
    }

    /// A follow that named no session goes on in it once it is another than
    /// the one it follows.
    async fn next_following(
        &self,
        daemon: &dyn Daemon,
        following: &Following,
    ) -> Result<Option<Following>> {
        if following.named {
            return Ok(None);
        }
        let current = self
            .reported_sessions(&following.source.session.space)
            .await?;
        let followed = &following.source.session.session.session;
        if current
            .first()
            .is_none_or(|current| &current.session == followed)
        {
            return Ok(None);
        }
        let space = SpaceSelector::id(&following.source.session.space);
        let start = FollowStart {
            from: BTreeMap::new(),
            tail: following.reads.tail,
        };
        Ok(Some(
            self.session_to_follow(daemon, &space, None, start).await?,
        ))
    }
}

#[derive(Debug)]
pub enum Stopped {
    /// A daemon restart holds operations off.
    Restarting,
    Revoked,
    /// The session's files could not be looked for or read.
    Unreadable(anyhow::Error),
}

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Restarting => f.write_str("the daemon is restarting"),
            Self::Revoked => f.write_str("the follow's scope token was revoked"),
            Self::Unreadable(error) => write!(f, "{error:#}"),
        }
    }
}

impl std::error::Error for Stopped {}

/// The client's connection, for the scope token the follow came with.
pub struct Client<'a> {
    pub daemon: &'a dyn Daemon,
    pub writer: OwnedWriteHalf,
    pub id: u64,
    pub scope: Option<ScopeToken>,
}

impl Client<'_> {
    /// Sends under a daemon operation of its own, so a follow holds off a
    /// restart only while it writes. [`Stopped::Restarting`] once a restart
    /// holds operations off.
    pub async fn send(&mut self, body: Body) -> Result<()> {
        let Some(_operation) = self.daemon.spaces().gates.try_operation() else {
            return Err(Stopped::Restarting.into());
        };
        protocol::write(&mut self.writer, &Response::new(self.id, body)).await
    }

    /// [`Self::send`] in the frames `body` takes, as a large batch of
    /// events does.
    pub async fn send_paged(&mut self, body: Body) -> Result<()> {
        let Some(_operation) = self.daemon.spaces().gates.try_operation() else {
            return Err(Stopped::Restarting.into());
        };
        frames::write_frames(&mut self.writer, Response::new(self.id, body)).await
    }

    /// Ends a follow that ended as `followed` says: a stop the client hears
    /// of, or one it follows again after.
    async fn end(&mut self, followed: Result<()>) -> Result<()> {
        let Err(error) = followed else {
            return Ok(());
        };
        match error.downcast::<Stopped>() {
            // The client follows again on the replacement.
            Ok(Stopped::Restarting) => Ok(()),
            Ok(Stopped::Revoked) => self.refuse_scope().await,
            Ok(Stopped::Unreadable(error)) => self.fail(&error).await,
            Err(error) => Err(error),
        }
    }

    /// A follow reads more only while its scope token acts for a caller.
    /// [`Stopped::Revoked`] once it does not.
    async fn ensure_scoped(&self) -> Result<()> {
        match self
            .daemon
            .coordination()
            .still_scoped(self.daemon.coordination_daemon(), self.scope.as_ref())
            .await?
        {
            true => Ok(()),
            false => Err(Stopped::Revoked.into()),
        }
    }

    async fn refuse_scope(&mut self) -> Result<()> {
        let body = Body::error(ErrorCode::ScopeDenied, "expired or unknown workspace scope");
        self.send(body).await
    }

    async fn fail(&mut self, error: &anyhow::Error) -> Result<()> {
        let message = format!("could not follow the session's files: {error:#}");
        self.send(Body::error(ErrorCode::OperationFailed, message))
            .await
    }
}

/// Keeps where each file now ends.
async fn send_gained(client: &mut Client<'_>, following: &mut Following) -> Result<()> {
    let found = locate(&following.source).await;
    let Some(found) = found.map_err(Stopped::Unreadable)? else {
        return Ok(());
    };
    for file in found.files.files {
        let path = found.directory.join(&file);
        send_file_gained(client, &path, file, &mut following.reads).await?;
    }
    Ok(())
}

/// Where `file` of the session is. Refuses a file the session does not
/// have, so a read reaches no other file.
async fn file_path(source: &SessionSource, file: &Path) -> Result<PathBuf> {
    match listed(locate(source).await?, file) {
        Some(path) => Ok(path),
        None => {
            let session = &source.session.session.session;
            let message = format!("session {session} has no file {}", file.display());
            Err(Refusal::new(Reason::NotFound, message).into())
        }
    }
}

/// Where `file` is, when it is one of `found`, the session's files, by
/// the name they are listed under.
fn listed(found: Option<transcripts::Found>, file: &Path) -> Option<PathBuf> {
    let found = found?;
    let known = found.files.files.iter().any(|known| known == file);
    known.then(|| found.directory.join(file))
}

/// None while the tool has written none.
async fn locate(source: &SessionSource) -> Result<Option<transcripts::Found>> {
    let (store, environments) = (source.store, source.environments.clone());
    let session = source.session.session.session.clone();
    tokio::task::spawn_blocking(move || {
        transcripts::find(store, &environments.each(), session.as_str())
    })
    .await
    .context("look for the session's files")?
}

/// Keeps where the file now ends, and checks the follow's scope token
/// before each read. A file that is gone, as one its tool replaced, may come
/// back, so the follow waits. One that cannot be read otherwise ends the
/// follow. A file written anew, shorter, comes again from offset 0 as a
/// reset. One the follow reads for the first time starts at its tail, when
/// the follow has one, and comes even when it is empty, so the client learns
/// it was emptied.
pub async fn send_file_gained(
    client: &mut Client<'_>,
    path: &Path,
    file: PathBuf,
    reads: &mut Reads,
) -> Result<()> {
    loop {
        client.ensure_scoped().await?;
        let seen = reads.read.get(&file).copied();
        let first = seen.is_none();
        let (path, tail) = (path.to_owned(), reads.tail);
        let reading = tokio::task::spawn_blocking(move || read_on(&path, seen, tail));
        let gained = match reading.await.context("read a session file")? {
            Ok(gained) => gained,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => {
                let error = anyhow::Error::from(error).context(format!("read {}", file.display()));
                return Err(Stopped::Unreadable(error).into());
            }
        };
        let end = gained.offset + gained.bytes.len() as u64;
        reads.read.insert(
            file.clone(),
            ReadTo {
                offset: end,
                size: gained.size,
            },
        );
        if gained.bytes.is_empty() && !gained.rewritten && !first {
            return Ok(());
        }
        let bytes = SessionBytes {
            reset: gained.rewritten,
            ..SessionBytes::new(file.clone(), gained.offset, gained.size, &gained.bytes)
        };
        client.send(Body::SessionBytes(bytes)).await?;
        if gained.bytes.is_empty() {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests;
