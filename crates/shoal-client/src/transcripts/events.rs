mod cursor;

use std::{ops::Range, path::PathBuf};

use agent_sessions::Page;
use anyhow::Result;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::{
    protocol::{Body, SpaceMethod},
    space_names::SpaceSelector,
    transcripts::{
        FollowedSession,
        events::{EventsStart, FileIdentity, SessionEvents, SessionPage},
    },
};

use super::follow::{Follow, Reading};
use crate::{
    connection::{Daemon, request},
    files::FileRead,
};
use cursor::Cursor;

/// A follow of an agent's session's events.
pub struct EventFollow<D>(Follow<D, Events>);

impl<D: Daemon> EventFollow<D> {
    pub async fn next(&mut self) -> Result<FollowedEvents> {
        self.0.next().await
    }
}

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
    let cursor = Cursor::holding(start.from);
    Ok(EventFollow(
        Follow::open(daemon, space, session, Events, cursor).await?,
    ))
}

/// Reading a session's files as the events the daemon parses from them.
struct Events;

impl Reading for Events {
    type Cursor = Cursor;
    type Start = EventsStart;
    type Item = FollowedEvents;

    fn start(&self, cursor: &mut Cursor) -> EventsStart {
        EventsStart {
            from: cursor.resume(),
        }
    }

    fn method(
        space: SpaceSelector,
        session: Option<AgentSessionId>,
        start: EventsStart,
        again: bool,
    ) -> SpaceMethod {
        SpaceMethod::FollowSessionEvents {
            space,
            session,
            start,
            again,
        }
    }

    fn session(followed: FollowedSession) -> FollowedEvents {
        FollowedEvents::Session(followed)
    }

    fn take(cursor: &mut Cursor, body: Body) -> Result<Option<FollowedEvents>> {
        match body {
            Body::SessionEvents(events) => Ok(cursor.take(events).map(FollowedEvents::Events)),
            body => Err(body.unexpected("SessionEvents")),
        }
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
