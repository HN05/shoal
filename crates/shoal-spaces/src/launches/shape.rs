//! The shape of a launch: its mode, and whether the space it starts has a
//! worktree and a repository.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::launches::{LabelledMode, Launch, SeveralModes};

use crate::{
    config::modes::{self, ModeName, ModeShapes},
    model::ModeSpace,
    protocol::ConfigTarget,
    scope::Caller,
};
use shoal_core::launches::{
    self,
    shape::{LaunchSpace, SpaceSource},
};

pub struct Shape {
    /// Whether it opens a worktree for its space.
    pub worktree: bool,
    /// Whether a new worktree is on a branch, rather than at a commit.
    pub branch: bool,
    pub mode: ModeName,
    pub repository: bool,
}

impl Shape {
    /// Rather than a new space.
    pub(super) fn starts_worker(&self, launch: &Launch) -> bool {
        self.worktree && launch.in_workspace.is_some()
    }

    /// Whether `launch` takes an issue it cannot read by its URL: a chat
    /// its launch names needs no title from the issue, which its agent's
    /// start reads again.
    pub(super) fn takes_unread_issue(&self, launch: &Launch) -> bool {
        !self.worktree && launch.name.is_some()
    }
}

impl Spaces {
    /// In its [`Self::launch_mode`], refused where the labels of its item
    /// call for several modes.
    pub async fn launch_shape(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Shape> {
        let mode = self.launch_mode(daemon, launch, caller).await??;
        self.shape_in(daemon, launch, mode, caller).await
    }

    /// None where the labels of its item call for several modes, which a
    /// terminal's picker chooses among.
    pub(super) async fn checked_shape(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Option<Shape>> {
        match self.launch_mode(daemon, launch, caller).await? {
            Ok(mode) => self.shape_in(daemon, launch, mode, caller).await.map(Some),
            Err(_) => Ok(None),
        }
    }

    /// The one it names, else the one the labels of the issue or PR it names
    /// call for, else the [`launches::default_mode`]. Returns the modes the
    /// labels call for where they call for several.
    async fn launch_mode(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Result<ModeName, SeveralModes>> {
        if let Some(mode) = &launch.mode {
            return Ok(Ok(mode.clone()));
        }
        Ok(
            match self.labelled_launch_mode(daemon, launch, caller).await? {
                LabelledMode::Called(mode) => Ok(mode),
                LabelledMode::Several(several) => Err(several),
                LabelledMode::Unlabelled => Ok(launches::default_mode(launch)),
            },
        )
    }

    async fn shape_in(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        mode: ModeName,
        caller: &Caller,
    ) -> Result<Shape> {
        launches::ensure_mode_fits(launch, &mode)?;
        let LaunchSpace { space, branch } = self
            .launch_mode_space(daemon, launch, &mode, caller)
            .await?;
        Ok(Shape {
            worktree: space.worktree,
            branch,
            mode,
            repository: space.repository,
        })
    }

    /// `mode` must exist. In the existing workspace the launch names, it
    /// must open a worktree, so the agent is the workspace's own.
    pub(super) async fn launch_mode_space(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        mode: &ModeName,
        caller: &Caller,
    ) -> Result<LaunchSpace> {
        match launches::shape::space_source(launch, mode) {
            SpaceSource::Decided(space) => Ok(space.into()),
            SpaceSource::Workspace(workspace) => {
                let modes =
                    (self.target_modes(daemon, ConfigTarget::Space(workspace.clone()))).await?;
                launches::shape::ensure_worktree_mode(&modes, mode)?;
                Ok(ModeSpace::WORKSPACE.into())
            }
            SpaceSource::Modes => {
                let modes = self.launch_modes(daemon, launch, caller).await?;
                launches::shape::mode_space(&modes, mode)
            }
        }
    }

    /// [`Self::launch_modes`] for a client's start, which reads those of the
    /// machine its destination fixes.
    pub async fn requested_launch_modes(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<ModeShapes> {
        let mut launch = launch.clone();
        self.route_to_destination(daemon, &mut launch, caller)
            .await?;
        self.launch_modes(daemon, &launch, caller).await
    }

    /// As the machine it starts on defines them: through the hub for another
    /// joined machine it names, else here. Where this machine does not have
    /// the repository, reads the config that repository tracks, as a
    /// forwarded launch carries it or as the parent's machine reads it.
    pub async fn launch_modes(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<ModeShapes> {
        if let Some(machine) = self.machine_elsewhere(daemon, launch).await? {
            return self
                .modes_on_machine(daemon, &machine, launch, caller)
                .await;
        }
        let mut launch = launch.clone();
        let tracked = match self.read_carried(daemon, &mut launch).await? {
            Some(tracked) => Some(tracked),
            None => {
                self.inherited_tracked_config(daemon, &launch, caller)
                    .await?
            }
        };
        if let Some(tracked) = tracked {
            return Ok(modes::shapes(
                &daemon.settings().tracked_settings(&tracked)?.modes,
            ));
        }
        self.local_launch_modes(daemon, &launch, caller).await
    }

    /// From the settings of the target
    /// [`crate::launches::repository::settings_target`] finds.
    pub(super) async fn local_launch_modes(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<ModeShapes> {
        let state = self.launch_state(daemon, launch, caller).await?;
        let target = crate::launches::repository::settings_target(&state, launch).await?;
        self.target_modes(daemon, target).await
    }

    pub(super) async fn target_modes(
        &self,
        daemon: &dyn Daemon,
        target: ConfigTarget,
    ) -> Result<ModeShapes> {
        let settings = daemon
            .settings()
            .target_settings_with_templates(target)
            .await?;
        Ok(modes::shapes(&settings.modes))
    }

    pub(super) async fn launch_directory_workspace(
        &self,
        launch: &Launch,
    ) -> Result<Option<SpaceId>> {
        let Some(directory) = &launch.directory else {
            return Ok(None);
        };
        let Some(root) = shoal_git::containing_worktree(directory).await else {
            return Ok(None);
        };
        let workspaces = self.list_workspaces().await?;
        Ok((workspaces.into_iter())
            .find(|workspace| workspace.path == root)
            .map(|workspace| workspace.id))
    }
}

#[cfg(test)]
mod tests;
