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

pub(super) struct SoFar<'a> {
    pub found: Option<&'a RepositoryId>,
    pub modes: &'a ModeShapes,
    pub mode: Option<&'a ModeShape>,
    pub workspace: Option<&'a Workspace>,
}

impl Spaces {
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
        let without_repository = settling.mode.is_some_and(|mode| !mode.repository);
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

#[derive(Debug)]
enum StartTarget {
    Settled(ConfigTarget),
    OfBranch,
}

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

fn hosts_chat(launch: &Launch, modes: &ModeShapes) -> bool {
    let mode = (launch.mode.as_ref()).and_then(|mode| modes.get(mode.as_str()));
    launch.in_workspace.is_some() && mode.is_some_and(|mode| !mode.worktree)
}

#[cfg(test)]
mod tests;
