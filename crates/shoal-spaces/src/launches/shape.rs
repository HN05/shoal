use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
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
    pub worktree: bool,
    pub branch: bool,
    pub mode: ModeName,
    pub repository: bool,
}

impl Shape {
    pub(super) async fn implements(
        &self,
        daemon: &dyn Daemon,
        repo: &shoal_ids::repository_ids::RepositoryId,
    ) -> Result<bool> {
        let settings = daemon
            .settings()
            .repository_settings_with_templates(repo)
            .await?;
        Ok(modes::get(&settings.modes, &self.mode)?.implements)
    }

    pub(super) fn starts_worker(&self, launch: &Launch) -> bool {
        self.worktree && launch.in_workspace.is_some()
    }

    /// A chat its launch names needs no title from the issue, which its agent's
    /// start reads again.
    pub(super) fn takes_unread_issue(&self, launch: &Launch) -> bool {
        !self.worktree && launch.name.is_some()
    }
}

impl Spaces {
    pub async fn launch_shape(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Shape> {
        let mode = self.launch_mode(daemon, launch, caller).await??;
        self.shape_in(daemon, launch, mode, caller).await
    }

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
                LabelledMode::Unlabelled => Ok(ModeName::DEFAULT),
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
        crate::config::modes::ensure_startable(&mode)?;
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

    pub async fn requested_launch_modes(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<ModeShapes> {
        let mut launch = launch.clone();
        launch.target = launches::decide_arguments(&launch)?;
        let unregistered = self.name_written_repository(daemon, &mut launch).await?;
        self.route_to_destination(daemon, &mut launch, caller)
            .await?;
        // A start that stays registers the repository, whose own modes
        // nothing here can read before that.
        if unregistered.is_some() && launch.machine.is_none() {
            (launch.repository, launch.directory) = (None, None);
        }
        self.launch_modes(daemon, &launch, caller).await
    }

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
}

#[cfg(test)]
mod tests;
