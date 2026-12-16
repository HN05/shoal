//! The steps of cleanup and removal that only a space with a worktree
//! takes.
mod candidacy;
mod for_all;
mod held;
mod removal;

pub use held::HeldStages;

pub(crate) use removal::Registration;
pub use removal::WorktreeRemoval;
pub use removal::WorktreeStage;
#[cfg(any(test, feature = "test-support"))]
pub use removal::removal_options;
