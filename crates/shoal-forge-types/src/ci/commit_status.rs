use shoal_states::states;

use crate::ci::check_state::CheckState;

states!(
    StatusState: Variants {
        Pending => "pending",
        Success => "success",
        Failure => "failure",
    }
);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitStatus {
    /// A later post with the same context replaces the status on the forge.
    pub context: String,
    pub state: StatusState,
    pub description: String,
    pub target_url: Option<String>,
}

impl StatusState {
    pub fn shows(self, check: CheckState) -> bool {
        match self {
            Self::Pending => !check.complete(),
            Self::Success => check.passed(),
            Self::Failure => check.complete() && !check.passed(),
        }
    }
}

#[cfg(test)]
mod tests;
