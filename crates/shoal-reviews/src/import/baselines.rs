//! The reviews a PR held on the forge when its workspace first read them,
//! which imports skip, so a workspace imports only what people write after.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State};

use crate::forge::items::reference::ItemRef;

shoal_store::stored_record! {
    pub(crate) BaselineKind(Baseline) kind forge_review_baselines {
        const REFERENCES: &'static [Reference<Baseline>] = &[
            Reference::kind::<shoal_store::space_records::SpaceKind>(
                "space",
                |baseline| Some(Key::new(baseline.workspace_id.as_str())),
                OnRemove::Cascade,
            ),
        ];

        fn key(baseline: &Baseline) -> Key {
            baseline_key(&baseline.workspace_id, &baseline.pull)
        }

        fn space(baseline: &Baseline) -> Option<SpaceId> {
            Some(baseline.workspace_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = BaselineWriter;
    samples = tests::baselines();
}

fn baseline_key(workspace: &SpaceId, pull: &ItemRef) -> Key {
    Key::of(&[workspace.as_str(), &pull.to_string()])
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Baseline {
    pub workspace_id: SpaceId,
    pub pull: ItemRef,
    /// The keys of the reviews the PR held then.
    pub keys: Vec<String>,
}

/// The baseline of `pull` in the workspace `workspace`, once recorded.
pub(crate) fn of(state: &State, workspace: &SpaceId, pull: &ItemRef) -> Option<Baseline> {
    state
        .get::<BaselineKind>(&baseline_key(workspace, pull))
        .cloned()
}

#[cfg(test)]
mod tests;
