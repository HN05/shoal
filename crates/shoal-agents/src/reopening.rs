use anyhow::Result;
use shoal_store::Write;

use crate::daemon::CompletionRecords;
use crate::follow_ups::{Call, FollowUps};
use crate::model::Space;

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
