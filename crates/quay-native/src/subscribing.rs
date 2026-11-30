//! Following the daemon's records through a subscription, again after each
//! loss.
use std::time::Duration;

use quay_core::{Msg, replica::Source};
use shoal_client::{
    connection::Connector,
    subscriptions::{Event, Subscription},
};
use shoal_protocol::{subscriptions::records::Topic, time::UnixTime};
use tokio::sync::mpsc;

use crate::reason;

/// How long a lost subscription waits before it subscribes again.
const RETRY: Duration = Duration::from_secs(2);

/// Report each update of a subscription to `topics` until the receiver of
/// `messages` goes, and each loss of its connection, subscribing again
/// after each.
pub(crate) async fn follow(
    connector: Connector,
    topics: Vec<Topic>,
    messages: mpsc::UnboundedSender<Msg>,
) {
    loop {
        let error = match Subscription::open(connector.clone(), topics.clone()).await {
            Ok(subscription) => report(subscription, &messages).await,
            Err(error) => error,
        };
        let lost = Msg::SourceLost {
            source: Source::local(),
            reason: reason(&error),
        };
        if messages.send(lost).is_err() {
            return;
        }
        tokio::time::sleep(RETRY).await;
    }
}

/// Report each update of `subscription`, and each loss of its connection
/// while it reconnects, returning why it ended. A gone receiver ends it too.
async fn report(
    mut subscription: Subscription<Connector>,
    messages: &mpsc::UnboundedSender<Msg>,
) -> anyhow::Error {
    loop {
        let msg = match subscription.next_event().await {
            Ok(Event::Update(update)) => Msg::Records {
                source: Source::local(),
                update,
                at: UnixTime::now(),
            },
            Ok(Event::Disconnected) => Msg::SourceLost {
                source: Source::local(),
                reason: "the daemon closed the connection".to_owned(),
            },
            Err(error) => return error,
        };
        if messages.send(msg).is_err() {
            return anyhow::anyhow!("the client stopped");
        }
    }
}
