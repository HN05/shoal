use shoal_states::states;

use crate::ci::check_state::CheckState;

states!(
    /// The states Shoal posts a commit status in, which every forge has.
    StatusState: Variants {
        Pending => "pending",
        Success => "success",
        Failure => "failure",
    }
);

/// A commit status for Shoal to post on a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitStatus {
    /// The name the forge shows the status under, which a later post with
    /// the same context replaces.
    pub context: &'static str,
    pub state: StatusState,
    pub description: String,
    /// The page the status links to, if any.
    pub target_url: Option<String>,
}

impl StatusState {
    /// Whether a check the forge reports in `check` is a status in this
    /// state, however the forge names it.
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
