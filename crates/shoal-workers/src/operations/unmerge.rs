use anyhow::Result;
use shoal_protocol::protocol::operations::unmerge::UnmergeStepped;

use super::Reporter;
use crate::{caller::Caller, protocol::operations::Step};

pub(super) async fn unmerge(caller: Caller<'_>, reporter: &Reporter<'_>) -> Result<()> {
    reporter.step(Step::UnmergeStarted).await?;
    let worker = reporter.id;
    while crate::client::operations::step_unmerge(caller.paths, worker.to_owned()).await?
        == UnmergeStepped::GoesOn
    {}
    Ok(())
}
