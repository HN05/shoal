//! The merge queue's decisions read only a snapshot of the forge, so every
//! machine that drives a repository's queue takes the same step from the same
//! state. See [the merge queue](../../../docs/design/links.md#the-merge-queue).
mod comments;
pub mod committed;
mod decide;
pub mod driver;
pub mod gate;
pub(crate) mod notices;
pub mod queued;
pub mod rank;
pub mod record;
pub mod snapshot;
pub mod step;
mod verify;

pub use decide::decide;

use shoal_forge_types::capability::Capability;

/// What the queue needs of a forge: labels that queue PRs, who added each and
/// when, the head each went on at, and marking a landed PR merged. A forge
/// that lacks one cannot run it.
pub const CAPABILITIES: &[Capability] = &[
    Capability::Labels,
    Capability::LabelEvents,
    Capability::LabelHeads,
    Capability::MarkMerged,
];
