//! `--focus`: resuming one space's agent in this terminal.
use super::Resumes;
use crate::cli::context::CommandContext;
use anyhow::{Result, bail};

use super::{Options, Resuming, failed_starts, reports};
use crate::client::output::resume::Queued;

pub(super) async fn here<C: Resumes>(
    ctx: &CommandContext<C>,
    resuming: Resuming,
    options: Options,
) -> Result<i32> {
    let [space] = resuming.spaces.as_slice() else {
        bail!("--focus resumes the agent of one space");
    };
    if !resuming.reopened.is_empty() {
        let reopened = Queued {
            reopened: resuming.reopened,
            ..Queued::default()
        };
        reports::queued(ctx, &reopened)?;
    }
    let present = super::space::present_space(ctx, &space.selector).await?;
    shoal_workers::resume::space::refuse_held_preparation(&ctx.paths, &present).await?;
    let change = options.change.as_ref();
    if options.execution.is_none()
        && let Some(failed) = failed_starts::of(ctx, &space.selector).await?
    {
        return failed_starts::retry_here(ctx, &failed, change).await;
    }
    super::space::here(ctx, space.selector.clone(), options.execution, change).await
}
