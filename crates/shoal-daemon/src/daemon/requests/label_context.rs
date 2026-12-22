use std::{path::Path, sync::Arc};

use anyhow::Result;
use shoal_daemon_base::callers::Caller;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{protocol::ConfigTarget, space_names::SpaceSelector};
use shoal_resolver::daemon::Repositories;

use super::super::Manager;

pub(super) enum Location {
    Space(SpaceId),
    Checkout(RepositoryId),
}

pub(super) async fn resolve(
    manager: &Arc<Manager>,
    caller: &Caller,
    space: Option<&SpaceSelector>,
    directory: Option<&Path>,
) -> Result<Option<Location>> {
    if let Some(id) = super::spaces::resolution_context(manager, caller, space).await? {
        return Ok(Some(Location::Space(id)));
    }
    let Some(directory) = directory else {
        return Ok(None);
    };
    if let Some((id, _)) =
        shoal_resolver::containing_worktree(&**manager, caller, directory, None).await?
    {
        return Ok(Some(Location::Space(id)));
    }
    Ok(Repositories::at_directory(&**manager, directory)
        .await?
        .map(|repo| Location::Checkout(repo.id)))
}

pub(super) async fn settings(
    manager: &Manager,
    caller: &Caller,
    context: Option<&Location>,
) -> Result<(ConfigTarget, Option<RepositoryId>)> {
    let repo = repository(manager, caller, context).await?;
    let target = match (context, &repo) {
        (Some(Location::Space(id)), _) => ConfigTarget::Space(SpaceSelector::id(id)),
        (_, Some(id)) => ConfigTarget::Repository(id.into()),
        (_, None) => ConfigTarget::Global,
    };
    Ok((target, repo))
}

pub(super) async fn repository(
    manager: &Manager,
    caller: &Caller,
    context: Option<&Location>,
) -> Result<Option<RepositoryId>> {
    let id = match context {
        Some(Location::Space(id)) => manager
            .spaces
            .space(&SpaceSelector::id(id))
            .await?
            .repository_id()
            .cloned(),
        Some(Location::Checkout(id)) => Some(id.clone()),
        None => return manager.coordination.caller_repository(caller).await,
    };
    if let Some(repo) = &id {
        manager
            .coordination
            .own_repository(
                manager,
                caller,
                &repo.into(),
                "scoped processes access only their own repository's settings",
            )
            .await?;
    }
    Ok(id)
}
