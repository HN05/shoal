use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::rollouts::Stage;
use shoal_store::{Key, State, Write};

use super::decide::Change;
use crate::time::UnixTime;

shoal_store::stored_record! {
    pub(crate) HubRolloutKind(HubRollout) kind hub_rollout {
        fn key(_: &HubRollout) -> Key {
            Key::new(ROLLOUT)
        }
    }
    schema = crate::SCHEMA;
    writer = HubRolloutWriter;
    samples = tests::rollouts();
}

const ROLLOUT: &str = "rollout";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct HubRollout {
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<i64>,
    pub started_at: UnixTime,
    pub hub: MemberId,
    pub machines: BTreeMap<MemberId, Stage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<End>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "end", rename_all = "snake_case")]
pub(crate) enum End {
    Switch,
    Switched { at: UnixTime },
    Cancelled { member: MemberId, stage: Stage },
}

pub(crate) fn get(state: &State) -> Option<&HubRollout> {
    state.get::<HubRolloutKind>(&Key::new(ROLLOUT))
}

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
