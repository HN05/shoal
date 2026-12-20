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
    /// Where a workspace's preparation stands. Each state after `Starting`
    /// is recorded before the step it names starts.
    PreparationState {
        /// Its worker has yet to ask for a step, and nothing has changed.
        Starting => "starting",
        Creating => "creating",
        SettingUp => "setting_up",
        Linking => "linking",
        RunningHook => "running_hook",
        /// Its agent is queued, from which the preparation no longer
        /// turns back: the queue may start the agent as it admits it.
        Queuing => "queuing",
        /// Its worktree or setup failed or was cancelled, and its agent is
        /// left in the queue for a retried setup.
        Deferring => "deferring",
    }
}

shoal_store::operation_lifecycle! {
    /// A workspace's preparation, which leaves out the steps it has no use
    /// for. It ends from any state, which forgets its operation.
    pub PreparationSteps(PreparationState) of SpaceOperations
    where kind = SpaceOperationKind::Preparation {
        Starting => Creating, SettingUp, Linking, RunningHook, Queuing, Deferring;
        Creating => SettingUp, Linking, RunningHook, Queuing, Deferring;
        SettingUp => Linking, RunningHook, Queuing, Deferring;
        Linking => RunningHook, Queuing;
        RunningHook => Queuing;
    }
}

/// What a preparation records: its steps, whom its worker acts as, and how
/// it stands with its worker.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PreparationRecord {
    pub(crate) steps: StoredSteps,
    /// The environment its worker runs in; the daemon's without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) env: Option<BTreeMap<String, String>>,
    /// A worktree its space writes, which it prepares in place of the one
    /// the space works in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) worktree: Option<WorktreeId>,
    /// The space in whose scope it runs; the user's without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) scope_space_id: Option<SpaceId>,
    /// What the machine that runs that space vouched for it at the start,
    /// where another machine runs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) vouched: Option<VouchedSpace>,
    /// The ID of the worker operation that carries it out, whose cancel
    /// cancels the preparation and whose reports alone it takes; none
    /// until this daemon run reserves one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) worker: Option<String>,
    /// Why its worktree or setup failed, which it ends with once its agent
    /// is left in the queue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) failure: Option<StoredFailure>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) cancelled: bool,
    /// A daemon that started after it began carries it out, so its workers
    /// act in the scope it recorded.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) resumed: bool,
}

impl PreparationRecord {
    /// The caller its workers act as: `starter`, whose request began it in
    /// this daemon run, or else the scope it recorded.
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

/// Why a preparation's worktree or setup did not finish, as its record
/// keeps it. Any other failure keeps only its message.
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
