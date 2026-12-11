//! Reading a space's session: following its events, again after each
//! loss, and reading its earlier pages.
use std::time::Duration;

use backon::ExponentialBuilder;
use quay_core::{Msg, effects::PageRead};
use shoal_client::{
    connection::Connector,
    transcripts::events::{FollowedEvents, follow_session_events, read_session_page},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    space_names::SpaceSelector,
    transcripts::events::{EventsRead, EventsStart, SessionPage},
};
use shoal_retry::Delays;
use tokio::sync::mpsc;

use crate::reason;

/// The waits before following again while no follow gets through. They
/// stay short, since a space without an agent has no session to follow
/// until one starts, and are spread, so the clients of a restarted daemon
/// do not all come back at once.
fn follows_again() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_max_delay(Duration::from_secs(5))
        .with_jitter()
}

/// Report the events of `space`'s current session until the receiver of
/// `messages` goes, and each loss of the follow, following again after
/// each from where it read each file to: a space gets its session once
/// its agent starts.
pub(crate) async fn follow(
    connector: Connector,
    space: SpaceId,
    messages: mpsc::UnboundedSender<Msg>,
) {
    let mut read = EventsStart::default();
    let mut delays = Delays::new(follows_again());
    loop {
        let error = report(&connector, &space, &messages, &mut read, &mut delays).await;
        let lost = Msg::SessionLost {
            space: space.clone(),
            reason: reason(&error),
        };
        if messages.send(lost).is_err() {
            return;
        }
        tokio::time::sleep(delays.take()).await;
    }
}

/// The page `read` names of `space`'s session, or why it cannot be read.
pub(crate) async fn page(
    connector: &Connector,
    space: &SpaceId,
    read: PageRead,
) -> Result<Box<SessionPage>, String> {
    let file = (read.file, read.identity);
    let selector = SpaceSelector::from(space);
    read_session_page(connector, selector, read.session, file, read.page)
        .await
        .map(Box::new)
        .map_err(|error| reason(&error))
}

/// Report what a follow of `space`'s session brings from where `read`
/// says, keeping there where it read each file to, and returning why it
/// ended. A gone receiver ends it too. What it brings starts `delays`
/// over.
async fn report(
    connector: &Connector,
    space: &SpaceId,
    messages: &mpsc::UnboundedSender<Msg>,
    read: &mut EventsStart,
    delays: &mut Delays,
) -> anyhow::Error {
    let selector = SpaceSelector::from(space);
    let start = read.clone();
    let mut follow = match follow_session_events(connector.clone(), selector, None, start).await {
        Ok(follow) => follow,
        Err(error) => return error,
    };
    loop {
        let msg = match follow.next().await {
            Ok(FollowedEvents::Session(session)) => Msg::SessionFollowed {
                space: space.clone(),
                session: Box::new(session),
            },
            Ok(FollowedEvents::Events(events)) => {
                let identity = events.identity.clone();
                let read_to = EventsRead {
                    identity,
                    to: events.to,
                };
                read.from.insert(events.file.clone(), read_to);
                Msg::SessionEvents {
                    space: space.clone(),
                    events,
                }
            }
            Err(error) => return error,
        };
        delays.reset();
        if messages.send(msg).is_err() {
            return anyhow::anyhow!("the client stopped");
        }
    }
}
