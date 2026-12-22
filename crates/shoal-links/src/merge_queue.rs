//! The merge queue's decisions read only a snapshot of the forge, so every
//! machine that drives a repository's queue takes the same step from the same
//! state. See [the merge queue](../../../docs/design/links.md#the-merge-queue).
mod decide;
pub mod rank;
pub mod snapshot;
pub mod step;
mod verify;

pub use decide::decide;
