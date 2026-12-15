use super::{Options, Resumes, Resuming, failed_starts, reports};
use crate::cli::context::{CommandContext, Context};
use crate::client::output::{restore::Reopened, resume::Queued};
use anyhow::{Context as _, Result, bail};
use shoal_ids::execution_ids::ExecutionId;
use shoal_workers::resume::space::focused_execution;

pub(super) async fn here<C: Resumes>(
    ctx: &CommandContext<C>,
    resuming: Resuming,
    options: Options,
) -> Result<i32> {
    let [space] = resuming.spaces.as_slice() else {
        bail!("--focus resumes the agent of one space");
    };
    if space.machine.is_some() {
        return attach_reopened(ctx, resuming, options).await;
    }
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

pub(super) async fn reopened_execution(
    ctx: &Context,
    opened: &Reopened,
) -> Result<Option<ExecutionId>> {
    if opened.removed.launch.is_some() {
        return Ok(None);
    }
    let reporting = reports::Reporting(ctx);
    focused_execution(&ctx.paths, &opened.space, &reporting)
        .await
        .map(Some)
}

async fn attach_reopened<C: Resumes>(
    ctx: &CommandContext<C>,
    resuming: Resuming,
    options: Options,
) -> Result<i32> {
    let resume = super::agent_resume(ctx, &resuming, options);
    let report = super::outcomes::resume_each(ctx, resuming, &resume).await?;
    let code = reports::resumed(ctx, &report)?;
    if code != 0 || !ctx.on_terminal() {
        return Ok(code);
    }
    let Some((machine, entry)) = terminal_session(&report) else {
        return Ok(code);
    };
    let space = entry.space().context("the resumed agent has no space")?;
    crate::cli::commands::sessions::attach_started_entry(ctx, space.clone(), machine, entry.clone())
        .await
}

fn terminal_session(report: &Queued) -> Option<(&str, &crate::model::QueueEntry)> {
    let start = report.elsewhere.first()?;
    let entry = start.queued.iter().find(|entry| {
        entry.kind.starts_session() && crate::agents::chat_place(&entry.agent).is_none()
    })?;
    Some((&start.machine, entry))
}
