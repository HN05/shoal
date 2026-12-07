//! Following a space's agent session as the events the daemon parses from
//! its files, reading a file's earlier events by page, and fetching the
//! bodies the events name.
mod cursor;

use std::{ops::Range, path::PathBuf};

use agent_sessions::Page;
use anyhow::Result;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::{
    protocol::{Body, Responses, SpaceMethod},
    space_names::SpaceSelector,
    transcripts::{
        FollowedSession,
        events::{EventsStart, FileIdentity, SessionEvents, SessionPage},
    },
};
use tokio::{io::BufReader, net::UnixStream};

use crate::{
    connection::{self, Daemon, open_buffered, request},
    files::FileRead,
};
use cursor::Cursor;

/// A follow of an agent's session's events, on a connection of its own
/// until it is dropped. A daemon restart closes the connection; the follow
/// follows again on the replacement, from where it read each file to.
pub struct EventFollow<D> {
    daemon: D,
    space: SpaceSelector,
    /// The session it was asked for, none for the space's current one.
    named: Option<AgentSessionId>,
    responses: Option<Responses<BufReader<UnixStream>>>,
    /// The session it follows now.
    session: FollowedSession,
    /// Where it read each of the session's files to.
    cursor: Cursor,
    /// The session followed, until [`Self::next`] returns it.
    first: Option<FollowedSession>,
}

/// What a follow of a session's events brings.
#[derive(Debug, Clone, PartialEq)]
pub enum FollowedEvents {
    /// The session whose events come next: the one followed, and once the
    /// space goes on in another, that one.
    Session(FollowedSession),
    Events(SessionEvents),
}

/// Follows the events of `session` of `space`, else of its current one,
/// wherever the space runs. [`EventFollow::next`] brings the session, then
/// each file's events from where `start` says, then those of what its tool
/// appends. Fails at once when the daemon refuses, as for a space whose
/// machine is offline.
pub async fn follow_session_events<D: Daemon>(
    daemon: D,
    space: SpaceSelector,
    session: Option<AgentSessionId>,
    start: EventsStart,
) -> Result<EventFollow<D>> {
    let mut cursor = Cursor::holding(start.from);
    let bounded = EventsStart {
        from: cursor.resume(),
    };
    let (responses, followed) = open(&daemon, &space, &session, &bounded, false).await?;
    Ok(EventFollow {
        daemon,
        // Its number may name another space by the time it follows again.
        space: SpaceSelector::id(&followed.space),
        named: session,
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
    start: &EventsStart,
    again: bool,
) -> Result<(Responses<BufReader<UnixStream>>, FollowedSession)> {
    let method = SpaceMethod::FollowSessionEvents {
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

impl<D: Daemon> EventFollow<D> {
    /// What comes next, waiting for the session's tool to write more, and
    /// following again once a daemon restart closed the connection or the
    /// space's machine went out of reach.
    pub async fn next(&mut self) -> Result<FollowedEvents> {
        if let Some(session) = self.first.take() {
            return Ok(FollowedEvents::Session(session));
        }
        loop {
            let Some(responses) = &mut self.responses else {
                if let Some(session) = self.follow_again().await? {
                    return Ok(FollowedEvents::Session(session));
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
        let start = EventsStart {
            from: self.cursor.resume(),
        };
        let (daemon, space, named) = (&self.daemon, &self.space, &self.named);
        let (responses, followed) =
            connection::after_restart(|| open(daemon, space, named, &start, true)).await?;
        self.responses = Some(responses);
        if followed.session.session == self.session.session.session {
            return Ok(None);
        }
        Ok(Some(self.went_on_in(followed)))
    }

    /// What `body`, a frame of the follow, brings that it has not read
    /// yet, keeping where the events it carries end.
    fn take(&mut self, body: Body) -> Result<Option<FollowedEvents>> {
        match body {
            Body::FollowedSession(followed) => {
                Ok(Some(FollowedEvents::Session(self.went_on_in(followed))))
            }
            Body::SessionEvents(events) => Ok(self.cursor.take(events).map(FollowedEvents::Events)),
            body => Err(body.unexpected("SessionEvents")),
        }
    }

    /// `followed`, another session, which its offsets do not hold for.
    fn went_on_in(&mut self, followed: FollowedSession) -> FollowedSession {
        self.cursor = Cursor::default();
        self.session = followed.clone();
        followed
    }
}

/// The events of `page` of `file`, a file of `session` of `space`, newest
/// first, wherever the space runs. Refused once the file is no longer the
/// one `identity` names, as when its tool wrote it anew.
pub async fn read_session_page(
    daemon: &impl Daemon,
    space: SpaceSelector,
    session: AgentSessionId,
    (file, identity): (PathBuf, FileIdentity),
    page: Page,
) -> Result<SessionPage> {
    let method = SpaceMethod::ReadSessionPage {
        space,
        session,
        file,
        identity,
        page,
    };
    request(daemon, method).await
}

/// Where a body an event names lies: its range of the event's file, or a
/// file of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyAt {
    pub file: PathBuf,
    /// The file the event came from, for a body in it.
    pub identity: Option<FileIdentity>,
    /// None for all of the file.
    pub range: Option<Range<u64>>,
}

/// The bytes of a body of `session` of `space`, as the space's machine
/// reads them, on a connection of its own, so that it never holds up a
/// follow. Fails at once when the daemon refuses, as for a file its tool
/// wrote anew.
pub async fn read_session_body(
    daemon: &impl Daemon,
    space: SpaceSelector,
    session: AgentSessionId,
    at: BodyAt,
) -> Result<FileRead> {
    let method = SpaceMethod::ReadSessionBody {
        space,
        session,
        file: at.file,
        identity: at.identity,
        range: at.range,
    };
    FileRead::open(daemon, method).await
}
