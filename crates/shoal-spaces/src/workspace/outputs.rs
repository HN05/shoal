use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;

use crate::config::modes::{self, BuildOutputs, ModeName};
use crate::daemon::Daemon;

/// What the agents of `mode` need in a new worktree of `repository`.
pub(crate) async fn of_mode(
    daemon: &dyn Daemon,
    repository: &RepositoryId,
    mode: &ModeName,
) -> Result<BuildOutputs> {
    let settings = daemon
        .settings()
        .repository_settings_with_templates(repository)
        .await?;
    Ok(modes::get(&settings.modes, mode)?.outputs())
}

/// A restored space keeps its mode even when the config no longer defines it,
/// and its worktree then takes the outputs as any other does.
pub(crate) async fn of_kept_mode(
    daemon: &dyn Daemon,
    repository: &RepositoryId,
    mode: Option<&ModeName>,
) -> Result<BuildOutputs> {
    let Some(mode) = mode else {
        return Ok(BuildOutputs::Seeded);
    };
    let settings = daemon
        .settings()
        .repository_settings_with_templates(repository)
        .await?;
    Ok((settings.modes.get(mode.as_str())).map_or(BuildOutputs::Seeded, |mode| mode.outputs()))
}
