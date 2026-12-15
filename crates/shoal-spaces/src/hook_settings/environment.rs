use std::collections::BTreeMap;

use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;

use crate::{
    Spaces,
    config::Effective,
    daemon::Daemon,
    model::{Repository, RepositoryPart, Space, Workspace},
};

impl Spaces {
    /// Creates the temporary directory when it is missing. `repository` is
    /// the space's own, the registered one a chat without one acts in, or
    /// none.
    pub async fn hook_environment<P: RepositoryPart>(
        &self,
        daemon: &dyn Daemon,
        space: &Space<P>,
        repository: Option<&RepositoryId>,
        settings: &Effective,
    ) -> Result<BTreeMap<String, std::ffi::OsString>> {
        (self.environment_from_settings(daemon, space, repository, settings, true)).await
    }

    /// The post-remove hook runs once the temporary directory is gone, so it
    /// keeps the inherited `TMPDIR`.
    pub async fn removed_workspace_environment(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<BTreeMap<String, std::ffi::OsString>> {
        let settings = daemon.settings().workspace_settings(workspace).await?;
        let repository = Some(workspace.repository_id());
        (self.environment_from_settings(daemon, workspace, repository, &settings, false)).await
    }

    async fn environment_from_settings<P: RepositoryPart>(
        &self,
        daemon: &dyn Daemon,
        space: &Space<P>,
        repository: Option<&RepositoryId>,
        settings: &Effective,
        with_tmp_dir: bool,
    ) -> Result<BTreeMap<String, std::ffi::OsString>> {
        let repository = match repository {
            Some(id) => Some(
                daemon
                    .repositories()
                    .repository(crate::repository::Selector::from(id))
                    .await?,
            ),
            None => None,
        };
        let ports = (self.records.leases()).workspace_ports(&self.store.state(), &space.id);
        let caches = match &repository {
            Some(repository) => crate::caches::directories(repository, &settings.caches)?,
            None => BTreeMap::new(),
        };
        let tmp_dir = match with_tmp_dir {
            true => {
                let own =
                    (repository.as_ref()).filter(|_| space.repository.repository_id().is_some());
                (self.tmp_layout(own, space.workdir.root_dir()))
                    .map(|layout| layout.prepare(&space.id))
                    .transpose()?
            }
            false => None,
        };
        Ok(crate::env::render_configured_environment(
            &settings.env,
            space,
            repository.as_ref().map(Repository::display_name),
            &ports,
            &caches,
            tmp_dir.as_deref(),
        ))
    }
}
