//! A resume's restore of a stopped agent, which says its space's work is not
//! finished, withdraws the space's completion in the restore's transaction.
use anyhow::Result;
use shoal_store::Write;

use crate::daemon::CompletionRecords;
use crate::follow_ups::{Call, FollowUps};
use crate::model::Space;

/// Withdraw the completion of the `space` that a
/// [`crate::daemon::Reopening`] prepared, in the transaction `tx` that
/// records its agent's restore. None where the preparation kept the
/// completion.
pub(crate) fn reopen(
    tx: &Write<'_>,
    completions: &dyn CompletionRecords,
    space: Option<&Space>,
) -> Result<FollowUps> {
    let Some(space) = space else {
        return Ok(FollowUps::default());
    };
    let reopened = completions.reopen_for_resume(tx, space)?;
    Ok(FollowUps::call(Call::Reopened(reopened)))
}
