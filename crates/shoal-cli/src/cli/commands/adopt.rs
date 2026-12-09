//! Adopting a worktree, or reclaiming a recorded one whose ownership is unverified.
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::reach::Question;
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};

use super::recovery::reconcile;
use crate::{
    cli::{
        args::workspace::AdoptArgs,
        commands::repositories,
        context::{CommandContext, Context},
        leaf::LeafCommand,
        output::{Palette, Style},
        shell, ui,
    },
    model::{Workspace, WorktreeRepository},
    repository,
};
use shoal_protocol::recovery::{DirectoryState, ReconcileOptions};
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for AdoptArgs {
    const PATH: &'static [&'static str] = &["adopt"];
    type Output = Workspace;
}

pub(in crate::cli::commands) async fn adopt(
    ctx: &CommandContext<AdoptArgs>,
    path: PathBuf,
    repository: Option<String>,
    copy: bool,
) -> Result<i32> {
    let path = repositories::absolute(ctx, path)?;
    if !copy && let Some(workspace) = unverified_workspace_at(ctx, &path).await? {
        ensure_recorded_repository(ctx, &workspace, repository.as_deref()).await?;
        return reclaim(ctx, workspace).await;
    }
    let repository = match repository {
        Some(repository) => ui::repository_selector(repository)?,
        None => worktree_repository(ctx, &path).await?.into(),
    };
    let workspace = crate::client::workspaces::adopt(&ctx.paths, repository, path, copy).await?;
    ctx.emit(
        &format!(
            "{} {} {} (normal cleanup applies)",
            if copy {
                "Copied and adopted"
            } else {
                "Adopted"
            },
            Palette::stdout(ctx.json).paint(Style::Heading, &workspace.name),
            super::preparation::location_phrase(&workspace),
        ),
        workspace.clone(),
    )?;
    shell::navigate(ctx, &workspace.path)?;
    Ok(0)
}

/// The workspace recorded at `path` whose worktree exists but whose ownership
/// Shoal cannot verify, which adopting it again reclaims.
async fn unverified_workspace_at(ctx: &Context, path: &Path) -> Result<Option<Workspace>> {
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
    Ok(reports
        .iter()
        .any(|report| report.directory == DirectoryState::Unverified)
        .then_some(workspace))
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
        ui::repository_selector(selector.to_owned())?,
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

/// Re-establish ownership of `workspace`'s worktree at its recorded path,
/// which the user confirmed by adopting it, then repair it as doctor did.
async fn reclaim(ctx: &CommandContext<AdoptArgs>, workspace: Workspace) -> Result<i32> {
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
    ctx.emit(
        &format!(
            "Reclaimed {} at {}",
            Palette::stdout(ctx.json).paint(Style::Heading, &workspace.name),
            workspace.path.display()
        ),
        crate::client::workspaces::inspect(SpaceSelector::id(&workspace.id))
            .send(&ctx.paths)
            .await?
            .workspace,
    )?;
    shell::navigate(ctx, &workspace.path)?;
    Ok(0)
}

/// The registered repository the daemon finds the worktree at `path`
/// belongs to, otherwise one chosen interactively among those it offers.
async fn worktree_repository(ctx: &Context, path: &Path) -> Result<RepositoryId> {
    let found = crate::client::repositories::worktree_repository(&ctx.paths, path.to_owned());
    let candidates = match found.await? {
        WorktreeRepository::Owner(repository) => return Ok(repository),
        WorktreeRepository::Candidates(candidates) => candidates,
    };
    ensure!(
        ctx.interactive(),
        "cannot infer the repository of {}; pass --repo <repository>",
        path.display()
    );
    let picked = ui::pick(
        ctx,
        "Repository> ",
        ui::repository_choices(candidates).await,
    )?;
    Ok(picked.into())
}
