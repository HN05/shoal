//! `shoal unmerge`'s operation: the worker asks the daemon for each step
//! until the unmerge ends. `docs/design/git.md` (Unmerge) describes the
//! steps.
use anyhow::Result;
use shoal_protocol::protocol::operations::unmerge::UnmergeStepped;

use super::Reporter;
use crate::{caller::Caller, protocol::operations::Step};

/// Have the daemon take the unmerge's steps one at a time until it ends.
pub(super) async fn unmerge(caller: Caller<'_>, reporter: &Reporter<'_>) -> Result<()> {
    reporter.step(Step::UnmergeStarted).await?;
    let worker = reporter.id;
    while crate::client::operations::step_unmerge(caller.paths, worker.to_owned()).await?
        == UnmergeStepped::GoesOn
    {}
    Ok(())
}
