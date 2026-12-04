//! What a space saved for `shoal resume` when its agents and commands
//! stopped.
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::processes::Identity;
use shoal_protocol::saved::{ClaimedSaved, Saved, SavedCommand, SavedSummary};

use anyhow::{Context as _, Result};

use crate::connection::{Daemon, Prepared, pages};
use shoal_protocol::{
    protocol::{RecoveryMethod, SavedPiece},
    space_names::SpaceSelector,
};

/// What the existing space `space` saved, reassembled from the pieces of
/// JSON the daemon sends it in.
pub async fn read(daemon: &impl Daemon, space: SpaceSelector) -> Result<Saved> {
    joined(daemon, RecoveryMethod::Saved { space }).await
}

/// Claim, for a restore the process `claimant` runs, the saved agent or
/// last session of `execution` in the existing space `space`, with the
/// stopped commands no other restore holds. The claim lasts until the
/// restored agent starts, [`release`] releases it or `claimant` ends.
pub async fn claim(
    daemon: &impl Daemon,
    space: SpaceSelector,
    execution: ExecutionId,
    claimant: Identity,
) -> Result<ClaimedSaved> {
    let method = RecoveryMethod::ClaimSaved {
        space,
        execution,
        claimant,
    };
    joined(daemon, method).await
}

/// Release what this process claimed of `executions` in the existing space
/// `space` for a restore that did not start.
pub fn release(space: SpaceSelector, executions: Vec<ExecutionId>) -> Prepared<()> {
    Prepared::new(RecoveryMethod::ReleaseSaved { space, executions })
}

/// Take the stopped commands of the existing space `space` that no restore
/// holds, which the daemon forgets, for this process to report them once.
pub async fn take_commands(
    daemon: &impl Daemon,
    space: SpaceSelector,
) -> Result<Vec<SavedCommand>> {
    joined(daemon, RecoveryMethod::TakeCommands { space }).await
}

/// The answer to `method`, which the daemon sends in pieces of its JSON.
async fn joined<T: serde::de::DeserializeOwned>(
    daemon: &impl Daemon,
    method: RecoveryMethod,
) -> Result<T> {
    let pieces = pages::<SavedPiece>(daemon, method).await?;
    let json: String = pieces.into_iter().map(|piece| piece.0).collect();
    serde_json::from_str(&json).context("the daemon sent invalid saved work")
}

/// What each space this caller sees saved, in brief, for those that saved
/// anything, in one read for listings and pickers.
pub async fn summaries(daemon: &impl Daemon) -> Result<Vec<SavedSummary>> {
    pages(daemon, RecoveryMethod::SavedSummaries).await
}

/// Have the daemon forget the saved agents and commands of `executions` in
/// the existing space `space`, which this process restored without a tracked
/// wrapper.
pub fn restored(space: SpaceSelector, executions: Vec<ExecutionId>) -> Prepared<()> {
    Prepared::new(RecoveryMethod::Restored { space, executions })
}

#[cfg(test)]
mod tests;
