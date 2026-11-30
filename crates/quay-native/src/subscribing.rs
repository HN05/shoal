//! Following the daemon's records through a subscription, again after each
//! loss.
use std::time::Duration;

use quay_core::{Msg, replica::Source};
use shoal_client::{connection::Connector, subscriptions::Subscription};
use shoal_protocol::{subscriptions::records::Topic, time::UnixTime};
use tokio::sync::mpsc;

use crate::reason;

/// How long a lost subscription waits before it subscribes again.
const RETRY: Duration = Duration::from_secs(2);

/// Report each update of a subscription to `topics` until the receiver of
/// `messages` goes, subscribing again after each loss.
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

/// Report each update of `subscription`, returning why it ended. A gone
/// receiver ends it too.
async fn report(
    mut subscription: Subscription<Connector>,
    messages: &mpsc::UnboundedSender<Msg>,
) -> anyhow::Error {
    loop {
        let update = match subscription.next().await {
            Ok(update) => update,
            Err(error) => return error,
        };
        let msg = Msg::Records {
            source: Source::local(),
            update,
            at: UnixTime::now(),
        };
        if messages.send(msg).is_err() {
            return anyhow::anyhow!("the client stopped");
        }
    }
}
