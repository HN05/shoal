use super::{CleanupArgs, Context, ManualCleanup, Report, ensure, show, ui};
use crate::cli::{context::CommandContext, leaf::Prints};
use anyhow::{Context as _, Result};
pub(super) use shoal_protocol::cleanup::machine::Resource;
use shoal_protocol::{cleanup::machine::Request, hub::MachineSelector};

pub(super) async fn run<C: Prints<Report>>(
    ctx: &CommandContext<C>,
    args: &CleanupArgs,
    machine: MachineSelector,
    resource: Resource,
) -> Result<i32> {
    let mut request = Request {
        machine: machine.named(),
        requester: std::process::id(),
        repository: args.repo.clone(),
        resource,
        confirmed: None,
    };
    let preview = Report {
        cleanup: send(ctx, request.clone()).await?,
        branches: Vec::new(),
    };
    let recovery = preview
        .cleanup
        .recovery
        .as_ref()
        .context("missing cleanup plan")?;
    if args.dry_run || (recovery.plan.outputs.is_empty() && recovery.plan.caches.is_empty()) {
        return show(ctx, preview);
    }
    if !args.yes {
        ensure!(
            ctx.interactive_output(),
            "preview with --dry-run and pass --yes to apply cleanup without a terminal"
        );
        super::render::render(&preview, false);
        ensure!(
            ui::confirm(ctx, "Apply this cleanup?", "--yes")?,
            "canceled"
        );
    }
    request.confirmed = Some(recovery.plan.clone());
    let mut cleanup = send(ctx, request).await?;
    include_preview(&mut cleanup, preview.cleanup);
    show(
        ctx,
        Report {
            cleanup,
            branches: Vec::new(),
        },
    )
}

fn include_preview(cleanup: &mut ManualCleanup, preview: ManualCleanup) {
    let Some(recovery) = &mut cleanup.recovery else {
        return;
    };
    let Some(listed) = preview.recovery else {
        return;
    };
    recovery.cache_estimates = listed.cache_estimates;
    cleanup.outputs.extend(
        preview
            .outputs
            .into_iter()
            .filter(|row| !recovery.plan.outputs.contains_key(&row.id)),
    );
    cleanup.caches.extend(
        preview
            .caches
            .into_iter()
            .filter(|row| !recovery.plan.caches.contains_key(&row.repository_id)),
    );
}

async fn send(ctx: &Context, request: Request) -> Result<ManualCleanup> {
    ctx.progress(
        "Checking cleanup",
        crate::client::removal::clean_machine(&ctx.paths, request),
    )
    .await
}
