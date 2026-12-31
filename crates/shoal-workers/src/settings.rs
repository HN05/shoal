use std::{collections::BTreeMap, ffi::OsString};

use anyhow::{Context as _, Result};

use crate::{
    client::connection::CommandPaths,
    config::{Config, Effective, repo::ConfigLayers},
    model::{PortReservation, Repository, Space},
    protocol::ConfigTarget,
};
use shoal_protocol::space_names::SpaceSelector;

pub async fn of(daemon: &CommandPaths, target: ConfigTarget) -> Result<Effective> {
    Ok(configuration(daemon, target).await?.1)
}

pub async fn configuration(
    daemon: &CommandPaths,
    target: ConfigTarget,
) -> Result<(Config, Effective)> {
    let layers: ConfigLayers = crate::client::config::config_layers(daemon, target).await?;
    crate::config::configuration(daemon, &layers)
}

pub async fn configured_environment(
    paths: &CommandPaths,
    space: &Space,
) -> Result<BTreeMap<String, OsString>> {
    // No request takes the user as a space.
    if space.id.is_root() {
        return repository_environment(paths, space).await;
    }
    let settings = of(paths, ConfigTarget::space(space)).await?;
    render(paths, space, &settings, &ports(paths, space).await?).await
}

/// The environment the repository of `space` configures, without the settings
/// and ports of the space itself.
pub async fn repository_environment(
    paths: &CommandPaths,
    space: &Space,
) -> Result<BTreeMap<String, OsString>> {
    let settings = of(paths, ConfigTarget::repository_of(space)).await?;
    render(paths, space, &settings, &[]).await
}

async fn render(
    paths: &CommandPaths,
    space: &Space,
    settings: &Effective,
    ports: &[PortReservation],
) -> Result<BTreeMap<String, OsString>> {
    let repo = repository(paths, space).await?;
    // Only the daemon creates them; tools create a missing cache, and
    // the daemon gives out hooks with the temporary directory created.
    let worktree = space.worktree().map(|worktree| &worktree.id);
    let caches = (repo.as_ref())
        .map(|repo| crate::caches::locate(repo, &settings.caches, worktree))
        .unwrap_or_default();
    Ok(crate::env::render_configured_environment(
        &settings.env,
        space,
        repo.as_ref().map(Repository::display_name),
        ports,
        &caches,
        space.tmp_dir.as_deref(),
    ))
}

async fn repository(paths: &CommandPaths, space: &Space) -> Result<Option<Repository>> {
    let Some(id) = space.repository_id() else {
        return Ok(None);
    };
    let repositories = crate::client::repositories::list(paths).await?;
    let repo = (repositories.into_iter()).find(|repo| repo.id == *id);
    repo.context("the space's repository is missing").map(Some)
}

async fn ports(paths: &CommandPaths, space: &Space) -> Result<Vec<PortReservation>> {
    match space.worktree() {
        Some(_) => Ok(
            crate::client::workspaces::inspect(SpaceSelector::id(&space.id))
                .send(paths)
                .await?
                .ports,
        ),
        _ => Ok(Vec::new()),
    }
}
