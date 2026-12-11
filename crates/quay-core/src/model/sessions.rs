//! Following the session of the agent whose thread the main view shows,
//! only while it shows it.
use std::{collections::BTreeSet, path::PathBuf};

use shoal_ids::{agent_session_ids::AgentSessionId, space_ids::SpaceId};
use shoal_protocol::transcripts::{
    FollowedSession,
    events::{SessionEvents, SessionPage},
};

use super::{Model, Selection};
use crate::{
    effects::{DaemonEffect, Effect, PageRead},
    transcript::Transcript,
};

/// The session the client follows.
#[derive(Debug, Clone, Default)]
pub(crate) struct Sessions {
    followed: Option<Followed>,
}

#[derive(Debug, Clone)]
struct Followed {
    space: SpaceId,
    /// The session its events come from, once the follow told it.
    session: Option<AgentSessionId>,
    transcript: Transcript,
    /// Why the follow was last lost, until it reports again.
    lost: Option<String>,
    earlier: EarlierPages,
}

/// The reads of the pages before what the client holds of a session.
#[derive(Debug, Clone, Default)]
struct EarlierPages {
    /// The files a page of which the client asked for and has no answer
    /// about yet.
    reading: BTreeSet<PathBuf>,
    /// Why the last read failed, until the next.
    failure: Option<String>,
}

/// What the client holds of a followed session lacks of its start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Earlier<'a> {
    /// Whether a read of an earlier page has yet to answer.
    pub(crate) reading: bool,
    pub(crate) failure: Option<&'a str>,
}

impl Sessions {
    /// What the followed session of `space` tells, when the client follows
    /// it.
    pub(crate) fn transcript_of(&self, space: &SpaceId) -> Option<&Transcript> {
        self.of(space).map(|followed| &followed.transcript)
    }

    /// What the client lacks of the start of `space`'s followed session,
    /// while it holds only the end of one of its files.
    pub(crate) fn earlier(&self, space: &SpaceId) -> Option<Earlier<'_>> {
        let followed = self.of(space)?;
        followed.transcript.earlier().next()?;
        Some(Earlier {
            reading: !followed.earlier.reading.is_empty(),
            failure: followed.earlier.failure.as_deref(),
        })
    }

    /// Why the follow of `space`'s session is lost, while it is.
    pub(crate) fn lost(&self, space: &SpaceId) -> Option<&str> {
        self.of(space)?.lost.as_deref()
    }

    fn of(&self, space: &SpaceId) -> Option<&Followed> {
        self.followed
            .as_ref()
            .filter(|followed| followed.space == *space)
    }

    fn of_mut(&mut self, space: &SpaceId) -> Option<&mut Followed> {
        self.followed
            .as_mut()
            .filter(|followed| followed.space == *space)
    }
}

impl Model {
    /// Follow the session of the space whose thread the main view shows,
    /// and stop following that of one it no longer shows.
    pub(super) fn follow_shown_session(&mut self) -> Vec<Effect> {
        let shown = match &self.ui.selection {
            Selection::Space(space) if self.replica.space(space).is_some() => Some(space.clone()),
            _ => None,
        };
        let followed = self
            .sessions
            .followed
            .as_ref()
            .map(|followed| &followed.space);
        if shown.as_ref() == followed {
            return Vec::new();
        }
        let mut effects = Vec::new();
        if self.sessions.followed.take().is_some() {
            effects.push(Effect::Daemon(DaemonEffect::StopSession));
        }
        if let Some(space) = shown {
            self.sessions.followed = Some(Followed {
                space: space.clone(),
                session: None,
                transcript: Transcript::default(),
                lost: None,
                earlier: EarlierPages::default(),
            });
            effects.push(Effect::Daemon(DaemonEffect::FollowSession { space }));
        }
        effects
    }

    /// The follow of `space`'s session reports events of `session`: those
    /// of another session than before replace what the client holds.
    pub(super) fn session_followed(&mut self, space: &SpaceId, session: FollowedSession) {
        let Some(followed) = self.sessions.of_mut(space) else {
            return;
        };
        followed.lost = None;
        let session = session.session.session;
        if followed.session.as_ref() != Some(&session) {
            followed.transcript = Transcript::default();
            followed.earlier = EarlierPages::default();
            followed.session = Some(session);
        }
    }

    /// Read the page before what the client holds of each file of
    /// `space`'s followed session, but those it reads already.
    pub(super) fn read_earlier_session(&mut self, space: SpaceId) -> Vec<Effect> {
        let Some(followed) = self.sessions.of_mut(&space) else {
            return Vec::new();
        };
        let Some(session) = followed.session.clone() else {
            return Vec::new();
        };
        let reads: Vec<_> = (followed.transcript.earlier())
            .filter(|earlier| !followed.earlier.reading.contains(earlier.file))
            .map(|earlier| PageRead {
                session: session.clone(),
                file: earlier.file.to_owned(),
                identity: earlier.identity.clone(),
                page: earlier.page,
            })
            .collect();
        if !reads.is_empty() {
            followed.earlier.failure = None;
        }
        (followed.earlier.reading).extend(reads.iter().map(|read| read.file.clone()));
        let read_page = |read| {
            let space = space.clone();
            Effect::Daemon(DaemonEffect::ReadSessionPage { space, read })
        };
        reads.into_iter().map(read_page).collect()
    }

    /// The read of the page before what the client holds of `file` of
    /// `space`'s session answered.
    pub(super) fn session_page_read(
        &mut self,
        space: &SpaceId,
        file: &std::path::Path,
        result: Result<Box<SessionPage>, String>,
    ) {
        let Some(followed) = self.sessions.of_mut(space) else {
            return;
        };
        followed.earlier.reading.remove(file);
        match result {
            Ok(page) => followed.transcript.prepend(*page),
            Err(reason) => followed.earlier.failure = Some(reason),
        }
    }

    pub(super) fn session_events(&mut self, space: &SpaceId, events: SessionEvents) {
        if let Some(followed) = self.sessions.of_mut(space) {
            followed.transcript.apply(events);
        }
    }

    pub(super) fn session_lost(&mut self, space: &SpaceId, reason: String) {
        if let Some(followed) = self.sessions.of_mut(space) {
            followed.lost = Some(reason);
        }
    }
}
