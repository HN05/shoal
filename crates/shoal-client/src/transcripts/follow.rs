use anyhow::Result;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::{
    protocol::{Body, Responses, SpaceMethod},
    space_names::SpaceSelector,
    transcripts::FollowedSession,
};
use tokio::io::BufReader;

use crate::connection::Stream;

use crate::connection::{self, Daemon, open_buffered};

/// What a follow of a session reads from its files: the request that follows
/// them from where its cursor read them to, and what each frame brings.
pub(crate) trait Reading {
    type Cursor: Default;
    type Start: Clone;
    type Item;

    /// Where a follow reads on from, as far as one request carries.
    fn start(&self, cursor: &mut Self::Cursor) -> Self::Start;

    /// The request that follows `session` of `space` from `start`; `again`
    /// for a follow that follows again on its own, which is no interaction
    /// with the agent.
    fn method(
        space: SpaceSelector,
        session: Option<AgentSessionId>,
        start: Self::Start,
        again: bool,
    ) -> SpaceMethod;

    fn session(followed: FollowedSession) -> Self::Item;

    /// What `body`, a frame of the follow other than a session, brings that
    /// `cursor` has not read yet, keeping where it ends.
    fn take(cursor: &mut Self::Cursor, body: Body) -> Result<Option<Self::Item>>;
}

/// A follow of an agent's session, on a connection of its own until it is
/// dropped. A daemon restart closes the connection; the follow follows
/// again on the replacement, from where it read each file to.
pub(crate) struct Follow<D, R: Reading> {
    daemon: D,
    space: SpaceSelector,
    /// The session it was asked for, none for the space's current one.
    named: Option<AgentSessionId>,
    reading: R,
    responses: Option<Responses<BufReader<Stream>>>,
    session: FollowedSession,
    cursor: R::Cursor,
    first: Option<FollowedSession>,
}

impl<D: Daemon, R: Reading> Follow<D, R> {
    /// Fails at once when the daemon refuses, as for a space whose machine
    /// is offline.
    pub(super) async fn open(
        daemon: D,
        space: SpaceSelector,
        named: Option<AgentSessionId>,
        reading: R,
        mut cursor: R::Cursor,
    ) -> Result<Self> {
        let start = reading.start(&mut cursor);
        let method = R::method(space, named.clone(), start, false);
        let (responses, followed) = open(&daemon, method).await?;
        Ok(Self {
            daemon,
            // Its number may name another space by the time it follows again.
            space: SpaceSelector::id(&followed.space),
            named,
            reading,
            responses: Some(responses),
            session: followed.clone(),
            cursor,
            first: Some(followed),
        })
    }

    /// What comes next, waiting for the session's tool to write more, and
    /// following again once a daemon restart closed the connection or the
    /// space's machine went out of reach.
    pub(crate) async fn next(&mut self) -> Result<R::Item> {
        if let Some(session) = self.first.take() {
            return Ok(R::session(session));
        }
        loop {
            let Some(responses) = &mut self.responses else {
                if let Some(session) = self.follow_again().await? {
                    return Ok(R::session(session));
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
                    if let Some(item) = self.take(body?)? {
                        return Ok(item);
                    }
                }
            }
        }
    }

    /// Follow again on a new connection, giving a restarting daemon time to
    /// come back, from where each file was read to; the session it then
    /// follows when it is another.
    async fn follow_again(&mut self) -> Result<Option<FollowedSession>> {
        let start = self.reading.start(&mut self.cursor);
        let (daemon, space, named) = (&self.daemon, &self.space, &self.named);
        let (responses, followed) = connection::after_restart(|| {
            open(
                daemon,
                R::method(space.clone(), named.clone(), start.clone(), true),
            )
        })
        .await?;
        self.responses = Some(responses);
        if followed.session.session == self.session.session.session {
            return Ok(None);
        }
        Ok(Some(self.went_on_in(followed)))
    }

    fn take(&mut self, body: Body) -> Result<Option<R::Item>> {
        match body {
            Body::FollowedSession(followed) => Ok(Some(R::session(self.went_on_in(followed)))),
            body => R::take(&mut self.cursor, body),
        }
    }

    /// `followed`, another session, which the cursor's offsets do not hold
    /// for.
    fn went_on_in(&mut self, followed: FollowedSession) -> FollowedSession {
        self.cursor = R::Cursor::default();
        self.session = followed.clone();
        followed
    }
}

async fn open(
    daemon: &impl Daemon,
    method: SpaceMethod,
) -> Result<(Responses<BufReader<Stream>>, FollowedSession)> {
    let (stream, body) = open_buffered(daemon, method).await?;
    match body {
        Body::FollowedSession(followed) => Ok((Responses::new(stream), followed)),
        body => Err(body.unexpected("FollowedSession")),
    }
}
