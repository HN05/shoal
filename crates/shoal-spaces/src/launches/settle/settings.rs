//! Whose settings a start runs under, which every step of settling that
//! reads settings reads, by one rule: that of the launch's own
//! `home_settings`.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::launches::Launch;
use shoal_protocol::space_names::SpaceSelector;

use super::Round;
use crate::{
    config::{
        Effective,
        modes::{ModeShape, ModeShapes},
    },
    model::Workspace,
    protocol::ConfigTarget,
};
use shoal_core::launches;

/// What the start settled so far that its settings follow from.
pub(super) struct SoFar<'a> {
    pub found: Option<&'a RepositoryId>,
    pub modes: &'a ModeShapes,
    /// The definition of its mode, once settled.
    pub mode: Option<&'a ModeShape>,
    /// The existing workspace it goes into, once checked.
    pub workspace: Option<&'a Workspace>,
}

impl Spaces {
    /// The settings `launch` runs under, as far as it is settled.
    pub(super) async fn start_settings(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        settling: SoFar<'_>,
        round: &Round<'_>,
    ) -> Result<Effective> {
        // A repository the start carries, which this machine registers only
        // once a step needs it, gives the config it tracks.
        let carried =
            (launch.forwarded.as_ref()).and_then(|carried| carried.tracked_config.as_ref());
        let in_carried = settling.found.is_none()
            && round.carries_origin
            && settling.mode.is_none_or(|mode| mode.repository);
        if let (true, Some(tracked)) = (in_carried, carried) {
            return daemon.settings().tracked_settings(tracked);
        }
        let target = self.start_target(daemon, launch, settling, round).await?;
        daemon
            .settings()
            .target_settings_with_templates(target)
            .await
    }

    async fn start_target(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        settling: SoFar<'_>,
        round: &Round<'_>,
    ) -> Result<ConfigTarget> {
        let workspace = (settling.workspace)
            .map(|workspace| SpaceSelector::id(&workspace.id))
            .or_else(|| launches::shape::workspace_target(launch).and_then(space_of));
        let hosted = hosts_chat(launch, settling.modes);
        let setup = launch.setup.map(launches::shape::setup_space);
        let without_repository = match setup {
            Some(space) => !space.repository,
            None => settling.mode.is_some_and(|mode| !mode.repository),
        };
        let decided = start_target(without_repository, hosted, workspace, settling.found);
        if let StartTarget::Settled(target) = decided {
            return Ok(target);
        }
        let repositories = daemon.repositories().all().await?;
        let repository =
            (repositories.into_iter()).find(|repository| Some(&repository.id) == settling.found);
        let workspaces = match &launch.branch {
            Some(_) => self.launch_workspaces(daemon, round.caller).await?,
            None => Vec::new(),
        };
        crate::launches::repository::repository_target(launch, repository, &workspaces).await
    }
}

fn space_of(target: ConfigTarget) -> Option<SpaceSelector> {
    match target {
        ConfigTarget::Space(space) => Some(space),
        ConfigTarget::Repository(_) | ConfigTarget::Global => None,
    }
}

/// Whose settings a start runs under, as its launch's `home_settings`
/// reads them, or that the branch it names decides.
#[derive(Debug)]
enum StartTarget {
    Settled(ConfigTarget),
    /// The existing workspace that has the branch the launch names, else
    /// its repository's, else the global config.
    OfBranch,
}

/// The global config for a mode `without_repository`; the repository's for
/// a chat `hosted` in a workspace's worktree; else the `workspace`'s the
/// start goes into; else what its branch decides.
fn start_target(
    without_repository: bool,
    hosted: bool,
    workspace: Option<SpaceSelector>,
    found: Option<&RepositoryId>,
) -> StartTarget {
    if without_repository {
        return StartTarget::Settled(ConfigTarget::Global);
    }
    if hosted {
        return StartTarget::Settled(match found {
            Some(repository) => ConfigTarget::Repository(repository.clone().into()),
            None => ConfigTarget::Global,
        });
    }
    match workspace {
        Some(workspace) => StartTarget::Settled(ConfigTarget::Space(workspace)),
        None => StartTarget::OfBranch,
    }
}

/// Whether `launch` starts a chat in the worktree of the existing workspace
/// it names, in the mode it names, which `modes` define.
fn hosts_chat(launch: &Launch, modes: &ModeShapes) -> bool {
    let mode = (launch.mode.as_ref()).and_then(|mode| modes.get(mode.as_str()));
    launch.in_workspace.is_some() && mode.is_some_and(|mode| !mode.worktree)
}

#[cfg(test)]
mod tests;
