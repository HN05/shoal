use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_client::{connection::Daemon, subscriptions::Subscription};
use shoal_protocol::{
    protocol::ErrorCode,
    subscriptions::records::{Record, RecordKey, Topic},
};

use crate::{
    declaration::{Declaration, Effect, Method, Notification},
    failures::{Failure, Refused, SessionCode},
    session::Context,
};

pub const UPDATE: &str = "shoal/subscriptions/update";

/// Follow the records of `topics`: the reply gives the subscription's ID,
/// then `shoal/subscriptions/update` notifications bring a snapshot of
/// every record and each change after it, in order. Spaces, their links and
/// sessions are those the caller reads; threads, approval requests and
/// alerts those of the spaces it controls.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Subscribe {
    pub topics: Vec<Topic>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Subscribed {
    /// The subscription's ID on this connection, which its updates name.
    pub subscription: String,
}

/// The params of a `shoal/subscriptions/update` notification.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SubscriptionUpdate {
    pub subscription: String,
    pub update: Update,
}

#[derive(Debug, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Update {
    /// Every record the subscription covers, as it is now: first, and
    /// again once it reconnected after a daemon restart, which `resynced`
    /// marks. A record a resynced snapshot lacks was removed meanwhile.
    Snapshot {
        records: Vec<Keyed>,
        resynced: bool,
    },
    Changed {
        record: Box<Keyed>,
    },
    Removed {
        key: RecordKey,
    },
    /// The subscription ended, as when the caller's scope was revoked. No
    /// update follows; subscribe again to follow on.
    Ended {
        message: String,
        failure: Failure,
    },
}

/// A record with the key that names it, so a client matches a later change
/// or removal of the record, or its absence from a resynced snapshot.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Keyed {
    pub key: RecordKey,
    #[serde(flatten)]
    pub record: Record,
}

impl From<Record> for Keyed {
    fn from(record: Record) -> Self {
        Self {
            key: record.key(),
            record,
        }
    }
}

impl From<shoal_protocol::subscriptions::Update> for Update {
    fn from(update: shoal_protocol::subscriptions::Update) -> Self {
        use shoal_protocol::subscriptions::Update as Followed;
        match update {
            Followed::Snapshot { records, resynced } => Self::Snapshot {
                records: records.into_iter().map(Keyed::from).collect(),
                resynced,
            },
            Followed::Changed(record) => Self::Changed {
                record: Box::new(Keyed::from(*record)),
            },
            Followed::Removed(key) => Self::Removed { key },
        }
    }
}

impl Declaration for Subscribe {
    const NAME: &'static str = "shoal/subscriptions/subscribe";
    const CLIENT: Option<&'static str> = Some("shoal_client::subscriptions::Subscription::open");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::ScopeDenied];
    const NOTIFICATION: Option<Notification> = Some(Notification::of::<SubscriptionUpdate>(UPDATE));
    type Result = Subscribed;
}

impl Method for Subscribe {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Subscribed> {
        let subscription = Subscription::open(context.daemon.clone(), self.topics).await?;
        let replied = context.after_reply();
        let subscriptions = context.subscriptions();
        let subscription = subscriptions.start(subscription, replied, context.connection());
        Ok(Subscribed { subscription })
    }
}

/// Stop a subscription. No update for it follows the reply.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Unsubscribe {
    pub subscription: String,
}

impl Declaration for Unsubscribe {
    const NAME: &'static str = "shoal/subscriptions/unsubscribe";
    const CLIENT: Option<&'static str> = None;
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("subscription");
    type Result = ();
}

impl Method for Unsubscribe {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<()> {
        if context.subscriptions().stop(&self.subscription) {
            return Ok(());
        }
        let message = format!("this connection has no subscription {}", self.subscription);
        Err(Refused {
            code: SessionCode::NoSubscription,
            message,
        }
        .into())
    }
}
