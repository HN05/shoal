use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::hub::routing::VouchedSpace;
use shoal_protocol::protocol::operations::Failure;
use shoal_protocol::state::SpaceOperationKind;

use crate::scope::Caller;
use crate::space_operations::SpaceOperations;
use crate::starts::waiting::records::StoredSteps;
use crate::starts::waiting::scope_caller;

shoal_states::states! {
    /// Each state after `Starting` is recorded before the step it names starts.
    PreparationState {
        Starting => "starting",
        Creating => "creating",
        SettingUp => "setting_up",
        Linking => "linking",
        RunningHook => "running_hook",
        /// From here the preparation no longer turns back: the queue may start
        /// the agent as it admits it.
        Queuing => "queuing",
        Deferring => "deferring",
    }
}

shoal_store::operation_lifecycle! {
    pub PreparationSteps(PreparationState) of SpaceOperations
    where kind = SpaceOperationKind::Preparation {
        Starting => Creating, SettingUp, Linking, RunningHook, Queuing, Deferring;
        Creating => SettingUp, Linking, RunningHook, Queuing, Deferring;
        SettingUp => Linking, RunningHook, Queuing, Deferring;
        Linking => RunningHook, Queuing;
        RunningHook => Queuing;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PreparationRecord {
    pub(crate) steps: StoredSteps,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) env: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) worktree: Option<WorktreeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) scope_space_id: Option<SpaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) vouched: Option<VouchedSpace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) worker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) failure: Option<StoredFailure>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) cancelled: bool,
    /// A daemon that started after it began carries it out, so its workers act
    /// in the scope it recorded.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) resumed: bool,
}

impl PreparationRecord {
    pub(crate) fn worker_caller(&self, starter: &Caller) -> Caller {
        match self.resumed {
            true => self.recorded_caller(),
            false => starter.clone(),
        }
    }

    pub(crate) fn recorded_caller(&self) -> Caller {
        scope_caller(self.scope_space_id.clone(), self.vouched.clone())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum StoredFailure {
    WorktreeFailed { message: String },
    SetupFailed { message: String },
    SetupNotStarted { message: String },
    SetupUnverified { exit_code: i32 },
    Failed { message: String },
}

impl From<Failure> for StoredFailure {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::WorktreeFailed { message } => Self::WorktreeFailed { message },
            Failure::SetupFailed { message } => Self::SetupFailed { message },
            Failure::SetupNotStarted { message } => Self::SetupNotStarted { message },
            Failure::SetupUnverified { exit_code } => Self::SetupUnverified { exit_code },
            other => Self::Failed {
                message: (other.message()).map_or_else(|| other.code().to_string(), str::to_owned),
            },
        }
    }
}

impl From<StoredFailure> for Failure {
    fn from(failure: StoredFailure) -> Self {
        match failure {
            StoredFailure::WorktreeFailed { message } => Self::WorktreeFailed { message },
            StoredFailure::SetupFailed { message } => Self::SetupFailed { message },
            StoredFailure::SetupNotStarted { message } => Self::SetupNotStarted { message },
            StoredFailure::SetupUnverified { exit_code } => Self::SetupUnverified { exit_code },
            StoredFailure::Failed { message } => Self::Failed { message },
        }
    }
}
