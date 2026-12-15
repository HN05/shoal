use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Forwarding, Lifetime, Target};
use crate::subscriptions::records::Topic;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SubscriptionMethod {
    /// Long-lived: the records of `topics` the caller may read, as one
    /// [`super::Body::Records`] snapshot, then each record that changes as
    /// [`super::Body::RecordChanged`] and each one removed as
    /// [`super::Body::RecordRemoved`], until the client hangs up. A scoped
    /// caller covers its workspace and those split from it, without
    /// notifications. With `log`, the entries of one space's log too.
    /// With `open_items`, the open issues and PRs of those repositories,
    /// which their reader reads while anyone subscribes to them.
    Subscribe {
        topics: Vec<Topic>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        log: Option<crate::log::LogTopic>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        open_items: Vec<shoal_ids::repository_ids::RepositoryId>,
    },
}

impl SubscriptionMethod {
    pub fn lifetime(&self) -> Lifetime {
        match self {
            Self::Subscribe { .. } => Lifetime::Open,
        }
    }
}

impl SubscriptionMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::Subscribe { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::Subscribe { .. } => true,
        }
    }
}

impl SubscriptionMethod {
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::Subscribe {
                topics,
                log: Some(log),
                open_items,
            } if topics.is_empty() && open_items.is_empty() && log.space.is_none() => {
                Forwarding::Streamed
            }
            Self::Subscribe { .. } => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::Subscribe { .. } => None,
        }
    }
}
