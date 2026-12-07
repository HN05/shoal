//! Finding and following the files of a space's agent sessions, such as
//! transcripts: their bytes as their tools wrote them, and pages of their
//! [`events`] as the daemon parses them.
pub mod events;

use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::env::Environment;
use shoal_protocol::transcripts::{
    FollowStart, FollowedSession, ReadTo, SpaceSessions, Transcript, has_transcript, locate,
};

use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use tokio::{io::BufReader, net::UnixStream};

use crate::connection::{self, Daemon, open_buffered, request};
use shoal_protocol::protocol::{Body, Responses, SpaceMethod};
use shoal_protocol::space_names::SpaceSelector;

pub async fn space_sessions(daemon: &impl Daemon, space: SpaceSelector) -> Result<SpaceSessions> {
    request(daemon, SpaceMethod::SpaceSessions { space }).await
}

/// [`space_sessions`], each with its files on this machine.
pub async fn space_transcripts(
    daemon: &impl Daemon,
    space: SpaceSelector,
    inherited: &Environment,
) -> Result<Vec<Transcript>> {
    let sessions = space_sessions(daemon, space).await?;
    let home = daemon.paths().home.clone();
    let inherited = inherited.clone();
    tokio::task::spawn_blocking(move || locate(&home, &sessions, &inherited))
        .await
        .context("look for the sessions' files")
}

/// Whether this machine has the transcript of `agent`'s session `session`
/// of `space`, as [`has_transcript`] tells it for an agent that launches
/// with `configured` from a process that inherited `inherited`.
pub async fn session_transcript(
    daemon: &impl Daemon,
    space: SpaceSelector,
    (configured, inherited): (BTreeMap<String, std::ffi::OsString>, &Environment),
    agent: &shoal_protocol::agent::Agent,
    session: &AgentSessionId,
) -> Result<Option<bool>> {
    let sessions = space_sessions(daemon, space).await?;
    let home = daemon.paths().home.clone();
    let (agent, session, inherited) = (agent.clone(), session.clone(), inherited.clone());
    let had = move || {
        let process = (home.as_path(), &inherited);
        has_transcript(process, &sessions, &configured, &agent, &session)
    };
    tokio::task::spawn_blocking(had)
        .await
        .context("look for the session's transcript")
}

/// A follow of an agent's session, on a connection of its own until it is
/// dropped. A daemon restart closes the connection; the follow follows
/// again on the replacement, from where it read each file to.
pub struct SessionFollow<D> {
    daemon: D,
    space: SpaceSelector,
    /// The session it was asked for, none for the space's current one.
    named: Option<AgentSessionId>,
    /// Where it starts each file of a session it follows anew.
    tail: Option<u64>,
    responses: Option<Responses<BufReader<UnixStream>>>,
    /// The session it follows now.
    session: FollowedSession,
    /// Where it read each of the session's files to.
    cursor: Cursor,
    /// The session followed, until [`Self::next`] returns it.
    first: Option<FollowedSession>,
}

/// What a follow of a session brings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Followed {
    /// The session whose files' bytes come next: the one followed, and
    /// once the space goes on in another, that one.
    Session(FollowedSession),
    /// Bytes of the session's file `file`, relative to its tool's session
    /// directory, as its tool wrote them from `offset` on. Under a tail, a
    /// file's first bytes, and those of one whose offset a request left
    /// out, may start past what came of it before: [`read_session_file`]
    /// reads what lies between.
    Bytes {
        file: PathBuf,
        offset: u64,
        bytes: Vec<u8>,
        /// Its tool wrote the file anew, so what came of it before is gone.
        /// The bytes start at 0, or under a tail at the file's tail when
        /// the request left out where the follow read it to.
        reset: bool,
    },
}

/// Follows `session` of `space`, else its current one, wherever the space
/// runs. [`SessionFollow::next`] brings the session, then its files' bytes
/// from where `start` says, then what its tool appends. Its `from` holds
/// only for the session it names, or else for the space's current one.
/// Fails at once when the daemon refuses, as for a space whose machine is
/// offline.
pub async fn follow_session<D: Daemon>(
    daemon: D,
    space: SpaceSelector,
    session: Option<AgentSessionId>,
    start: FollowStart,
) -> Result<SessionFollow<D>> {
    let mut cursor = Cursor::holding(start.from);
    let bounded = FollowStart {
        from: cursor.resume(),
        tail: start.tail,
    };
    let (responses, followed) = open(&daemon, &space, &session, &bounded, false).await?;
    Ok(SessionFollow {
        daemon,
        // Its number may name another space by the time it follows again.
        space: SpaceSelector::id(&followed.space),
        named: session,
        tail: start.tail,
        responses: Some(responses),
        session: followed.clone(),
        cursor,
        first: Some(followed),
    })
}

/// `again` for a follow that follows again on its own, which is no
/// interaction with the agent.
async fn open(
    daemon: &impl Daemon,
    space: &SpaceSelector,
    session: &Option<AgentSessionId>,
    start: &FollowStart,
    again: bool,
) -> Result<(Responses<BufReader<UnixStream>>, FollowedSession)> {
    let method = SpaceMethod::FollowSession {
        space: space.clone(),
        session: session.clone(),
        start: start.clone(),
        again,
    };
    let (stream, body) = open_buffered(daemon, method).await?;
    match body {
        Body::FollowedSession(followed) => Ok((Responses::new(stream), followed)),
        body => Err(body.unexpected("FollowedSession")),
    }
}

impl<D: Daemon> SessionFollow<D> {
    /// What comes next, waiting for the session's tool to write more, and
    /// following again once a daemon restart closed the connection or the
    /// space's machine went out of reach.
    pub async fn next(&mut self) -> Result<Followed> {
        if let Some(session) = self.first.take() {
            return Ok(Followed::Session(session));
        }
        loop {
            let Some(responses) = &mut self.responses else {
                if let Some(session) = self.follow_again().await? {
                    return Ok(Followed::Session(session));
                }
                continue;
            };
            let response = match responses.next().await {
                Ok(response) => response,
                Err(error) if connection::stream_closed(&error) => {
                    self.responses = None;
                    continue;
                }
                Err(error) => return Err(error),
            };
            match response.body.into_result() {
                // As while the space's machine or the hub restarts.
                Err(error) if connection::machine_unreachable(&error) => self.responses = None,
                body => {
                    if let Some(followed) = self.take(body?)? {
                        return Ok(followed);
                    }
                }
            }
        }
    }

    /// Follow again on a new connection, giving a restarting daemon time to
    /// come back, from where each file was read to; the session it then
    /// follows when it is another.
    async fn follow_again(&mut self) -> Result<Option<FollowedSession>> {
        let start = FollowStart {
            from: self.cursor.resume(),
            tail: self.tail,
        };
        let (daemon, space, named) = (&self.daemon, &self.space, &self.named);
        let (responses, followed) =
            connection::after_restart(|| open(daemon, space, named, &start, true)).await?;
        self.responses = Some(responses);
        Ok(self.went_on_in(followed))
    }

    /// What `body`, a frame of the follow, brings that it has not read
    /// yet, keeping where the bytes it carries end.
    fn take(&mut self, body: Body) -> Result<Option<Followed>> {
        match body {
            Body::FollowedSession(followed) => {
                self.cursor = Cursor::default();
                self.session = followed.clone();
                Ok(Some(Followed::Session(followed)))
            }
            Body::SessionBytes(gained) => {
                let bytes = gained.bytes()?;
                let read = Chunk {
                    offset: gained.offset,
                    size: gained.size,
                    reset: gained.reset,
                };
                let unread = self.cursor.take(&gained.file, read, bytes);
                Ok(unread.map(|unread| Followed::Bytes {
                    file: gained.file,
                    offset: unread.offset,
                    bytes: unread.bytes,
                    reset: unread.reset,
                }))
            }
            body => Err(body.unexpected("SessionBytes")),
        }
    }

    /// `followed`, the session a follow opened again follows, when it is
    /// another than the one it followed, which its offsets no longer hold
    /// for.
    fn went_on_in(&mut self, followed: FollowedSession) -> Option<FollowedSession> {
        if followed.session.session == self.session.session.session {
            return None;
        }
        self.cursor = Cursor::default();
        self.session = followed.clone();
        Some(followed)
    }
}

/// Bytes of a session's file and its length when they were read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileBytes {
    pub offset: u64,
    pub size: u64,
    pub bytes: Vec<u8>,
}

/// The bytes of `file`, a file of `session` of `space`, in `range`,
/// wherever the space runs: as many as fit in a frame, and none past the
/// file's end. An app loads a session's earlier parts this way as its user
/// scrolls back.
pub async fn read_session_file(
    daemon: &impl Daemon,
    space: SpaceSelector,
    session: AgentSessionId,
    file: PathBuf,
    range: Range<u64>,
) -> Result<FileBytes> {
    let method = SpaceMethod::ReadSessionFile {
        space,
        session,
        file,
        offset: range.start,
        length: range.end.saturating_sub(range.start),
    };
    let read: shoal_protocol::transcripts::SessionBytes = request(daemon, method).await?;
    Ok(FileBytes {
        offset: read.offset,
        size: read.size,
        bytes: read.bytes()?,
    })
}

/// Where a chunk of a session file starts, how long the file was then, and
/// whether the daemon sends it again from 0 as written anew.
#[derive(Debug, Clone, Copy)]
struct Chunk {
    offset: u64,
    size: u64,
    reset: bool,
}

/// Bytes of a file a follow had not read, from `offset`; with `reset`, of a
/// file its tool wrote anew.
#[derive(Debug, PartialEq, Eq)]
struct Unread {
    offset: u64,
    bytes: Vec<u8>,
    reset: bool,
}

/// The most a follow spends of its request on where it read each file to,
/// well within a frame.
const RESUME_BYTES: usize = 32 << 10;

/// Where a follow read each of its session's files to, and what of them
/// the daemon sends again once it follows again.
#[derive(Debug, Default)]
struct Cursor {
    read: BTreeMap<PathBuf, ReadTo>,
    /// The files a follow opened again left out of where it read to, which
    /// the daemon sends from their start, with where it read each to.
    replaying: HashMap<PathBuf, ReadTo>,
}

impl Cursor {
    /// A cursor that read each file to where `from` says.
    fn holding(from: BTreeMap<PathBuf, ReadTo>) -> Self {
        Self {
            read: from,
            replaying: HashMap::new(),
        }
    }

    /// Where a follow reads on from: the files read furthest, as many as
    /// [`RESUME_BYTES`] holds; the daemon sends the others from their
    /// start, which [`Self::take`] skips to where it read them to.
    fn resume(&mut self) -> BTreeMap<PathBuf, ReadTo> {
        let mut read: Vec<_> = self.read.iter().collect();
        read.sort_by_key(|(_, read)| std::cmp::Reverse(read.offset));
        let mut from = BTreeMap::new();
        let mut spent = 0;
        self.replaying.clear();
        for (file, &read) in read {
            // Its path as JSON, its offset and size and what separates them.
            let cost = serde_json::to_string(file).map_or(usize::MAX, |path| path.len() + 64);
            if spent + cost <= RESUME_BYTES {
                spent += cost;
                from.insert(file.clone(), read);
            } else {
                self.replaying.insert(file.clone(), read);
            }
        }
        from
    }

    /// What of `bytes`, a `chunk` of `file`, the follow has not read,
    /// keeping where it read `file` to; none once it read them all before.
    /// A file the daemon resets, or that comes again shorter than it was
    /// when it read it, was written anew, so it comes as a reset from where
    /// the daemon started it.
    fn take(&mut self, file: &Path, chunk: Chunk, bytes: Vec<u8>) -> Option<Unread> {
        let Chunk { offset, size, .. } = chunk;
        let end = offset + bytes.len() as u64;
        let shorter = |seen: &ReadTo| size < seen.offset.max(seen.size);
        let reset = chunk.reset || self.replaying.get(file).is_some_and(shorter);
        if reset {
            self.replaying.remove(file);
        }
        let read = self.replaying.get(file).map(|seen| seen.offset);
        let (offset, bytes) = match read {
            Some(read) if end <= read => {
                // Read before, though the file's length is news, which a
                // later return tells a shorter file by.
                self.observe(file, size);
                if end == read {
                    self.replaying.remove(file);
                }
                return None;
            }
            Some(read) => {
                self.replaying.remove(file);
                let skip = read.saturating_sub(offset) as usize;
                (offset.max(read), bytes[skip..].to_vec())
            }
            None => (offset, bytes),
        };
        let read = ReadTo { offset: end, size };
        self.read.insert(file.to_owned(), read);
        Some(Unread {
            offset,
            bytes,
            reset,
        })
    }

    /// Keep that `file` is `size` long now, without moving where it was
    /// read to.
    fn observe(&mut self, file: &Path, size: u64) {
        let seen = [self.read.get_mut(file), self.replaying.get_mut(file)];
        for seen in seen.into_iter().flatten() {
            seen.size = size;
        }
    }
}

#[cfg(test)]
mod tests;
