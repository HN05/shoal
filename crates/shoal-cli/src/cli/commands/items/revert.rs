use crate::cli::ui::Acting;
use crate::cli::{args::changes::PrRevertArgs, context::CommandContext};
use anyhow::Result;

use super::{
    content::read_content,
    open::{print_warnings, report_proposed},
};
use crate::client::output::items::Revert;
use crate::{
    cli::{
        args::changes::{RevertArgs, RevertedPr},
        commands::operations,
        ui,
    },
    forge::items::create::PullOptions,
    protocol::operations::OperationRef,
};
use shoal_protocol::links::OpenOutcome;
use shoal_protocol::links::revert::RevertOutcome;

/// Start the daemon's revert from the chosen space and follow it to its
/// end.
pub(super) async fn revert(
    ctx: &CommandContext<PrRevertArgs>,
    selector: RevertedPr,
    args: RevertArgs,
) -> Result<i32> {
    let options = revert_args(args)?;
    let item = ui::named_item(ctx, selector.item).await?;
    let reverting = reverting();
    let space = ui::select_space(
        ctx,
        ui::maybe_space_of(ctx, selector.space).await?,
        ui::Fallback::Picker(&reverting),
    );
    let space = space.await?;
    let env = Some(crate::env::without_secrets(&ctx.env));
    let started = crate::client::operations::start_revert(space.clone(), item, options, env);
    let started = started.send(&ctx.paths).await?;
    let operation = OperationRef::in_space(started.id, space);
    let outcome: Box<RevertOutcome> = operations::follow_started(ctx, operation).await?;
    report(ctx, *outcome)
}

fn revert_args(args: RevertArgs) -> Result<PullOptions> {
    let (body, attachments) = read_content(args.body, args.files)?;
    Ok(PullOptions {
        title: args.title,
        body,
        base: None,
        draft: (args.draft || args.no_draft).then_some(args.draft),
        labels: args.labels,
        reviewers: args.reviewers,
        assignees: Vec::new(),
        milestone: None,
        attachments,
    })
}

fn report(ctx: &CommandContext<PrRevertArgs>, reverted: RevertOutcome) -> Result<i32> {
    if let Some(warning) = &reverted.warning {
        eprintln!("warning: {warning}");
    }
    let opened = match reverted.outcome {
        Some(OpenOutcome::Opened(opened)) => *opened,
        Some(OpenOutcome::Proposed(proposed)) => {
            return report_proposed(ctx, "Revert", &proposed);
        }
        None => anyhow::bail!("the revert ended without its PR"),
    };
    print_warnings(&opened);
    let workspace = reverted.workspace.map(|workspace| *workspace);
    let text = match &workspace {
        Some(workspace) => format!(
            "Revert opened from workspace {}: {}",
            workspace.name, opened.item.url
        ),
        None => format!("Revert opened: {}", opened.item.url),
    };
    ctx.emit(&text, Revert { opened, workspace })?;
    Ok(0)
}

/// A revert is opened from a workspace or a chat on this machine, whose
/// repository the revert's workspace is created in here.
pub(in crate::cli::commands) fn reverting() -> Acting {
    Acting::here(crate::client::spaces::status)
}
