//! The records of the preparations that wait: the steps each runs once it
//! starts, the environment it runs them in and what it waits for.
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
    /// A workspace's preparation that waits, which goes with the worktree
    /// it prepares.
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

/// A preparation that waits.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredPreparation {
    pub(super) workspace_id: SpaceId,
    /// The worktree it prepares, which the workspace works in.
    pub(super) worktree_id: WorktreeId,
    pub(super) steps: StoredSteps,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) env: Option<BTreeMap<String, String>>,
    /// The space in whose scope it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) scope_space_id: Option<SpaceId>,
    /// What the machine that runs that space vouched for it at the start,
    /// where another machine runs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) vouched: Option<VouchedSpace>,
    /// A launch's agent waits to open the workspace.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) for_agent: bool,
    pub(super) waits: StoredWait,
}

/// Record the preparation `waiting`, which waits for the first time.
pub(super) fn record(db: &Write<'_>, waiting: StoredPreparation) {
    db.put(&WaitingWriter::new(), waiting);
}

/// The preparation of the workspace `id`, while it waits.
pub(super) fn of(state: &State, id: &SpaceId) -> Option<StoredPreparation> {
    state.get::<WaitingKind>(&Key::new(id.as_str())).cloned()
}

/// Every preparation that waits.
pub(super) fn all(state: &State) -> Vec<StoredPreparation> {
    state.all::<WaitingKind>().cloned().collect()
}

/// The workspace whose waiting preparation starts the agent of the launch
/// from `firing`.
pub(crate) fn of_firing(state: &State, firing: &FiringId) -> Option<SpaceId> {
    (state.all::<WaitingKind>())
        .find(|waiting| waiting.steps.launched_from(firing))
        .map(|waiting| waiting.workspace_id.clone())
}

/// Record that the preparation `waiting` now waits for `waits`.
pub(super) fn wait_for(db: &Write<'_>, waiting: StoredPreparation, waits: &PreparationWait) {
    let waits = waits.clone().into();
    db.put(
        &WaitingWriter::new(),
        StoredPreparation { waits, ..waiting },
    );
}

/// Forget the preparation of the workspace `id`, which starts or goes.
pub(super) fn forget(db: &Write<'_>, id: &SpaceId) {
    db.remove(&WaitingWriter::new(), &Key::new(id.as_str()));
}

/// What the preparation of the workspace `id` waits for, while it waits.
pub fn waits(state: &State, id: &SpaceId) -> Option<PreparationWait> {
    Some(of(state, id)?.waits.into())
}

/// Whether the preparation of the workspace `id` waits.
pub(crate) fn waiting(state: &State, id: &SpaceId) -> bool {
    state.get::<WaitingKind>(&Key::new(id.as_str())).is_some()
}

/// What a preparation waits for.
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

/// The steps of a waiting preparation.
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
    /// The launch whose agent starts in the workspace: the one the
    /// preparation queues, or else the one its caller starts itself.
    pub(crate) fn launch(&self) -> Option<&QueuedLaunch> {
        self.agent.as_deref().or(self.waiting.as_deref())
    }

    /// Whether an agent they start comes from the launch of `firing`.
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
