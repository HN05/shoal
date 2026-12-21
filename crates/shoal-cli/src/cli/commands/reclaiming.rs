use std::path::Path;

use anyhow::{Result, ensure};
use shoal_protocol::reach::Question;
use shoal_protocol::recovery::{DirectoryState, ReconcileOptions};
use shoal_protocol::space_names::SpaceSelector;

use super::recovery::reconcile;
use crate::{
    cli::{context::Context, ui},
    model::Workspace,
    repository,
};

/// The workspace recorded at `path` whose worktree exists but whose
/// ownership Shoal cannot verify, which adopting it again reclaims. A
/// `repository` the command names must be the one it is recorded in.
pub(super) async fn unverified_workspace_at(
    ctx: &Context,
    path: &Path,
    repository: Option<&str>,
) -> Result<Option<Workspace>> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let Some(workspace) = crate::client::spaces::list(&ctx.paths, Question::Control)
        .await?
        .into_workspaces()
        .into_iter()
        .find(|workspace| workspace.path == path)
    else {
        return Ok(None);
    };
    let reports = reconcile(ctx, &workspace, ReconcileOptions::default()).await?;
    let unverified = (reports.iter()).any(|report| report.directory == DirectoryState::Unverified);
    if !unverified {
        return Ok(None);
    }
    ensure_recorded_repository(ctx, &workspace, repository).await?;
    Ok(Some(workspace))
}

async fn ensure_recorded_repository(
    ctx: &Context,
    workspace: &Workspace,
    repository: Option<&str>,
) -> Result<()> {
    let Some(selector) = repository else {
        return Ok(());
    };
    let repositories = crate::client::repositories::list(&ctx.paths).await?;
    let selected = repository::select(
        &repositories,
        ui::named_repository(ctx, selector.to_owned()).await?,
        &crate::cli::checkouts::origins(),
    )
    .await?;
    ensure!(
        selected.id == *workspace.repository_id(),
        "{} is recorded in another repository than {selector}",
        workspace.name
    );
    Ok(())
}

/// Repairs `workspace` and takes its worktree back, answering with the
/// workspace as it is then.
pub(super) async fn reclaim(ctx: &Context, workspace: Workspace) -> Result<Workspace> {
    let options = ReconcileOptions {
        repair: true,
        reclaim: true,
        ..Default::default()
    };
    let reports = reconcile(ctx, &workspace, options).await?;
    let issues = shoal_protocol::recovery::Report::issues_of(&reports);
    ensure!(
        issues.is_empty(),
        "could not reclaim {}: {issues}",
        workspace.name
    );
    let inspected = crate::client::workspaces::inspect(SpaceSelector::id(&workspace.id))
        .send(&ctx.paths)
        .await?;
    Ok(inspected.workspace)
}
