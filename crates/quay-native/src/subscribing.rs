//! Following the daemon's records through a subscription, again after each
//! loss.
use std::time::Duration;

use anyhow::Result;
use quay_core::{Msg, replica::Source};
use shoal_client::{
    connection::Connector,
    subscriptions::{Event, Subscription},
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{subscriptions::records::Topic, time::UnixTime};
use tokio::sync::mpsc;

use crate::reason;

/// How long a lost subscription waits before it subscribes again.
const RETRY: Duration = Duration::from_secs(2);

/// What a subscription follows.
#[derive(Debug, Clone)]
pub(crate) enum Followed {
    Topics(Vec<Topic>),
    /// A repository's open issues and PRs.
    OpenItems(RepositoryId),
}

impl Followed {
    /// The source its records come from.
    fn source(&self) -> Source {
        match self {
            Self::Topics(_) => Source::local(),
            Self::OpenItems(repository) => Source::open_items(repository),
        }
    }

    async fn subscribe(&self, connector: Connector) -> Result<Subscription<Connector>> {
        match self {
            Self::Topics(topics) => Subscription::open(connector, topics.clone()).await,
            Self::OpenItems(repository) => {
                Subscription::follow_open_items(connector, vec![repository.clone()]).await
            }
        }
    }
}

/// Report each update of a subscription to `followed` until the receiver
/// of `messages` goes, and each loss of its connection, subscribing again
/// after each.
pub(crate) async fn follow(
    connector: Connector,
    followed: Followed,
    messages: mpsc::UnboundedSender<Msg>,
) {
    let source = followed.source();
    loop {
        let error = match followed.subscribe(connector.clone()).await {
            Ok(subscription) => report(subscription, &source, &messages).await,
            Err(error) => error,
        };
        let lost = Msg::SourceLost {
            source: source.clone(),
            reason: reason(&error),
        };
        if messages.send(lost).is_err() {
            return;
        }
        tokio::time::sleep(RETRY).await;
    }
}

/// Report each update of `subscription` as coming from `source`, and each
/// loss of its connection while it reconnects, returning why it ended. A
/// gone receiver ends it too.
async fn report(
    mut subscription: Subscription<Connector>,
    source: &Source,
    messages: &mpsc::UnboundedSender<Msg>,
) -> anyhow::Error {
    loop {
        let msg = match subscription.next_event().await {
            Ok(Event::Update(update)) => Msg::Records {
                source: source.clone(),
                update,
                at: UnixTime::now(),
            },
            Ok(Event::Disconnected) => Msg::SourceLost {
                source: source.clone(),
                reason: "the daemon closed the connection".to_owned(),
            },
            Err(error) => return error,
        };
        if messages.send(msg).is_err() {
            return anyhow::anyhow!("the client stopped");
        }
    }
}
