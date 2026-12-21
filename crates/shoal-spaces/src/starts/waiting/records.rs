use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{firing_ids::FiringId, space_ids::SpaceId, worktree_ids::WorktreeId};
use shoal_protocol::hub::routing::VouchedSpace;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State, Write};
use std::collections::BTreeMap;

use crate::forge::items::reference::ItemInput;
use crate::model::PreparationWait;
use crate::protocol::operations::{Preparation, QueuedLaunch};

shoal_store::stored_record! {
    pub(crate) WaitingKind(StoredPreparation) kind waiting_preparations {
        const REFERENCES: &'static [Reference<StoredPreparation>] = &[Reference::kind::<shoal_store::workspace_records::WorkspaceKind>("worktree",
            |waiting| Some(Key::new(waiting.worktree_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(waiting: &StoredPreparation) -> Key {
            Key::new(waiting.workspace_id.as_str())
        }

        fn space(waiting: &StoredPreparation) -> Option<SpaceId> {
            Some(waiting.workspace_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = WaitingWriter;
    samples = tests::waiting();
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredPreparation {
    pub(super) workspace_id: SpaceId,
    pub(super) worktree_id: WorktreeId,
    pub(super) steps: StoredSteps,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) env: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) scope_space_id: Option<SpaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) vouched: Option<VouchedSpace>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) for_agent: bool,
    pub(super) waits: StoredWait,
}

pub(super) fn record(db: &Write<'_>, waiting: StoredPreparation) {
    db.put(&WaitingWriter::new(), waiting);
}

pub(super) fn of(state: &State, id: &SpaceId) -> Option<StoredPreparation> {
    state.get::<WaitingKind>(&Key::new(id.as_str())).cloned()
}

pub(super) fn all(state: &State) -> Vec<StoredPreparation> {
    state.all::<WaitingKind>().cloned().collect()
}

pub(crate) fn of_firing(state: &State, firing: &FiringId) -> Option<SpaceId> {
    (state.all::<WaitingKind>())
        .find(|waiting| waiting.steps.launched_from(firing))
        .map(|waiting| waiting.workspace_id.clone())
}

pub(super) fn wait_for(db: &Write<'_>, waiting: StoredPreparation, waits: &PreparationWait) {
    let waits = waits.clone().into();
    db.put(
        &WaitingWriter::new(),
        StoredPreparation { waits, ..waiting },
    );
}

pub(super) fn forget(db: &Write<'_>, id: &SpaceId) {
    db.remove(&WaitingWriter::new(), &Key::new(id.as_str()));
}

pub fn waits(state: &State, id: &SpaceId) -> Option<PreparationWait> {
    Some(of(state, id)?.waits.into())
}

pub(crate) fn waiting(state: &State, id: &SpaceId) -> bool {
    state.get::<WaitingKind>(&Key::new(id.as_str())).is_some()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "for", rename_all = "snake_case")]
pub(crate) enum StoredWait {
    Blockers { blocked_by: Vec<String> },
    Base { space: String },
    Copy { space: String },
    Disk,
    Stopped,
}

impl From<PreparationWait> for StoredWait {
    fn from(waits: PreparationWait) -> Self {
        match waits {
            PreparationWait::Blockers { blocked_by } => Self::Blockers { blocked_by },
            PreparationWait::Base { space } => Self::Base { space },
            PreparationWait::Copy { space } => Self::Copy { space },
            PreparationWait::Disk => Self::Disk,
            PreparationWait::Stopped => Self::Stopped,
        }
    }
}

impl From<StoredWait> for PreparationWait {
    fn from(waits: StoredWait) -> Self {
        match waits {
            StoredWait::Blockers { blocked_by } => Self::Blockers { blocked_by },
            StoredWait::Base { space } => Self::Base { space },
            StoredWait::Copy { space } => Self::Copy { space },
            StoredWait::Disk => Self::Disk,
            StoredWait::Stopped => Self::Stopped,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredSteps {
    pub(crate) setup: bool,
    pub(crate) post_setup: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) pr: Option<ItemInput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) agent: Option<Box<QueuedLaunch>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) waiting: Option<Box<QueuedLaunch>>,
}

impl StoredSteps {
    pub(crate) fn launch(&self) -> Option<&QueuedLaunch> {
        self.agent.as_deref().or(self.waiting.as_deref())
    }

    fn launched_from(&self, firing: &FiringId) -> bool {
        [&self.agent, &self.waiting]
            .into_iter()
            .flatten()
            .filter_map(|launch| launch.source.as_ref()?.firing())
            .any(|launched| launched == firing)
    }
}

impl From<Preparation> for StoredSteps {
    fn from(steps: Preparation) -> Self {
        let Preparation {
            setup,
            post_setup,
            pr,
            agent,
            waiting,
        } = steps;
        Self {
            setup,
            post_setup,
            pr,
            agent,
            waiting,
        }
    }
}

impl From<StoredSteps> for Preparation {
    fn from(steps: StoredSteps) -> Self {
        let StoredSteps {
            setup,
            post_setup,
            pr,
            agent,
            waiting,
        } = steps;
        Self {
            setup,
            post_setup,
            pr,
            agent,
            waiting,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
