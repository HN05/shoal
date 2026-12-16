use super::*;
use anyhow::{Context, ensure};
use shoal_core::config_file::edits::Edits;
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::{space_ids::SpaceId, worktree_ids::WorktreeNumber};
use shoal_protocol::labels::{Change, EditTarget, Query, Report};
use shoal_store::workspace_records::WorkspaceKind;

pub(super) async fn authorize(
    manager: &Manager,
    caller: &Caller,
    method: &ConfigMethod,
) -> Result<()> {
    let ConfigMethod::EditLabels { target, change, .. } = method else {
        unreachable!()
    };
    change.check(target.owner())?;
    match target {
        EditTarget::Repository(_) => {
            anyhow::bail!("only the user can edit shared repository settings")
        }
        EditTarget::Worktree(_) => Ok(()),
        EditTarget::Machine(_) | EditTarget::Profile(_) | EditTarget::Resource(_) => {
            manager
                .coordination
                .administer(manager, caller, method, None)
                .await
        }
    }
}

pub(super) async fn edit(
    manager: &Manager,
    caller: &Caller,
    context: Option<&SpaceId>,
    target: EditTarget,
    change: Change,
) -> Result<Report> {
    change.check(target.owner())?;
    let selector = target.selector();
    let context = match target {
        EditTarget::Profile(_) | EditTarget::Resource(_) => context,
        EditTarget::Repository(_) | EditTarget::Worktree(_) | EditTarget::Machine(_) => None,
    };
    match &target {
        EditTarget::Worktree(number) => worktree(manager, caller, *number, change).await?,
        EditTarget::Repository(number) => {
            let repository = manager
                .coordination
                .visible_repositories(manager, caller)
                .await?
                .into_iter()
                .find(|r| r.number == *number)
                .context("no such repository")?;
            manager
                .repositories
                .apply_config_edits(manager, &repository.id, true, Edits::Labels(target, change))
                .await?;
        }
        EditTarget::Machine(number) => {
            if let Some(number) = number {
                let named = manager
                    .hub
                    .named_machine(manager, &number.get().to_string())
                    .await?;
                ensure!(
                    named.own,
                    "run shoal set m. on the machine whose labels you want to edit"
                );
            }
            global(manager, Edits::Labels(target, change)).await?;
        }
        EditTarget::Profile(_) | EditTarget::Resource(_) => {
            configured(manager, caller, context, target, change).await?
        }
    }
    super::super::overviews::labels::query(manager, caller, context, Query::Target(selector)).await
}

async fn worktree(
    manager: &Manager,
    caller: &Caller,
    number: WorktreeNumber,
    change: Change,
) -> Result<()> {
    let id = manager
        .store
        .state()
        .all::<WorkspaceKind>()
        .find(|row| row.worktree_number == number)
        .map(|row| row.id.clone())
        .context("no such worktree")?;
    manager
        .coordination
        .ensure_worktree(
            manager,
            caller,
            &id,
            Question::Control,
            format!("editing w{number} requires write access"),
        )
        .await?;
    manager.spaces.edit_worktree_labels(id, change).await
}

async fn configured(
    manager: &Manager,
    caller: &Caller,
    context: Option<&SpaceId>,
    target: EditTarget,
    change: Change,
) -> Result<()> {
    let config_target = if let Some(id) = context {
        manager
            .coordination
            .ensure_reaches_named(
                manager,
                caller,
                id,
                "cannot edit settings for this space".into(),
                Question::Control,
            )
            .await?;
        ConfigTarget::Space(SpaceSelector::id(id))
    } else {
        ConfigTarget::Global
    };
    let config = manager.config();
    let layers = manager
        .repositories
        .config_layers_from(manager, config_target, &config)
        .await?;
    let layer = config
        .stack(&layers)?
        .label_layer(&target)
        .with_context(|| format!("unknown {}", target.selector()))?;
    let edits = Edits::Labels(target, change);
    if layer.is_repository() {
        let id = context.context("no space for this repository setting")?;
        let space = manager.spaces.space(&SpaceSelector::id(id)).await?;
        let repo = space
            .repository_id()
            .context("this space has no repository")?;
        manager
            .coordination
            .own_repository(
                manager,
                caller,
                &repo.into(),
                "scoped processes edit only their own repository",
            )
            .await?;
        manager
            .repositories
            .apply_config_edits(manager, repo, false, edits)
            .await?;
        Ok(())
    } else {
        global(manager, edits).await
    }
}

async fn global(manager: &Manager, edits: Edits) -> Result<()> {
    let paths = manager.paths.clone();
    tokio::task::spawn_blocking(move || Config::apply_edits(&paths, &edits)).await??;
    manager.reload_config().await
}

#[cfg(test)]
mod tests;
