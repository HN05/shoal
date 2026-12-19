pub mod approval;
pub mod check_state;
pub mod checks;
pub mod commit_status;
pub mod job_failure;
pub mod run;
pub mod run_action;
pub mod run_view;
pub mod runner;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

use crate::capability::Capability;
use crate::ci::check_state::CheckState;
use crate::items::change::ItemChange;

states!(CiAction: ValueEnum {
    Rerun => "rerun",
    Cancel => "cancel",
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CiActed {
    pub url: String,
    pub action: CiAction,
    pub checks: Vec<String>,
}

states!(
    JobState {
        Failed => "failed",
        Waiting => "waiting",
        Running => "running",
        Finished => "finished",
        Cancelled => "cancelled",
    }
);

impl JobState {
    pub fn unfinished(self) -> bool {
        matches!(self, Self::Waiting | Self::Running)
    }

    pub fn rerunnable(self) -> bool {
        matches!(self, Self::Failed | Self::Cancelled)
    }
}

impl From<CheckState> for JobState {
    fn from(state: CheckState) -> Self {
        match state {
            CheckState::Waiting | CheckState::Queued => Self::Waiting,
            state if !state.complete() => Self::Running,
            state if state.failed() || state == CheckState::Cancelled => Self::Failed,
            _ => Self::Finished,
        }
    }
}

impl CiAction {
    pub fn applies_to(self) -> (fn(JobState) -> bool, &'static str) {
        match self {
            Self::Rerun => (JobState::rerunnable, "failed"),
            Self::Cancel => (JobState::unfinished, "running or waiting"),
        }
    }

    pub fn capability(self) -> Capability {
        match self {
            Self::Rerun => Capability::RerunJobs,
            Self::Cancel => Capability::CancelJobs,
        }
    }
}

impl From<CiAction> for ItemChange {
    fn from(action: CiAction) -> Self {
        match action {
            CiAction::Rerun => Self::Rerun,
            CiAction::Cancel => Self::Cancel,
        }
    }
}
