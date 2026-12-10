//! The hub's record of its rollout, which its restart keeps.
use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::rollouts::Stage;
use shoal_store::{Key, State, Write};

use super::decide::Change;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// The hub's rollout of a release to its machines, from its stage until
    /// the machines that follow run the release, or until the next request
    /// replaces one that ended without a switch.
    pub(crate) HubRolloutKind(HubRollout) kind hub_rollout {
        fn key(_: &HubRollout) -> Key {
            Key::new(ROLLOUT)
        }
    }
    schema = crate::SCHEMA;
    writer = HubRolloutWriter;
    samples = tests::rollouts();
}

/// The key of the one record of [`HubRolloutKind`].
const ROLLOUT: &str = "rollout";

/// A rollout: its release, each machine's stage and how the stage ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct HubRollout {
    pub target: String,
    /// The version of the state the target writes, once the hub staged it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<i64>,
    pub started_at: UnixTime,
    /// The hub's own machine.
    pub hub: MemberId,
    /// Each machine the stage counts and where it stands: the hub's own,
    /// and each the hub notified.
    pub machines: BTreeMap<MemberId, Stage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<End>,
}

/// How a rollout's stage ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "end", rename_all = "snake_case")]
pub(crate) enum End {
    /// The hub switches to the release.
    Switch,
    /// The hub runs the release since `at`, and the record waits for the
    /// machines that follow to run it too.
    Switched { at: UnixTime },
    /// `member` reported `stage`, which keeps it from the release.
    Cancelled { member: MemberId, stage: Stage },
}

/// The rollout the hub records.
pub(crate) fn get(state: &State) -> Option<&HubRollout> {
    state.get::<HubRolloutKind>(&Key::new(ROLLOUT))
}

/// Make `change` to the rollout recorded, returning the rollout it leaves.
pub(crate) fn apply(tx: &Write<'_>, change: Change) -> Option<HubRollout> {
    match change {
        Change::Keep => get(&tx.state()).cloned(),
        Change::Put(rollout) => {
            tx.put(&HubRolloutWriter::new(), rollout.clone());
            Some(rollout)
        }
        Change::Delete => {
            tx.remove(&HubRolloutWriter::new(), &Key::new(ROLLOUT));
            None
        }
    }
}

#[cfg(test)]
mod tests;
