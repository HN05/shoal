use std::sync::Arc;

use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, ensure};
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::{Member, directory::Listed};
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    accesses::records,
    fsutil::off_runtime,
    model::{Access, SpaceRef, Workspace, WorktreeAccess},
    scope::{Caller, unreached_worktree},
};
use shoal_daemon_base::callers::reach::worktrees::SpaceAccess;
use shoal_ids::worktree_ids::{WorktreeId, WorktreeNumber};

impl Spaces {
    pub async fn read(
        &self,
        daemon: &dyn Daemon,
        reader: &SpaceId,
        targets: &[SpaceSelector],
    ) -> Result<Vec<WorktreeAccess>> {
        let mut read = Vec::new();
        for target in targets {
            let workspace = self.readable_worktree(daemon, target).await?;
            read.push((
                workspace.id.clone(),
                workspace.repository.worktree.id.clone(),
            ));
        }
        let reader = reader.to_owned();
        self.store
            .write(move |tx| {
                for (id, worktree) in &read {
                    // A removal or conversion may have reserved it since.
                    crate::store::require_ready(&tx.state(), id)?;
                    ensure!(
                        records::grant_read(tx, &reader, worktree),
                        "this space writes the worktree of space {id} already"
                    );
                }
                Ok(records::of(&tx.state(), &reader))
            })
            .await
    }

    /// Returns the targets by ID, which the start grants, so a number another
    /// space takes meanwhile grants nothing the check did not reach.
    pub async fn check_reads(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        targets: &[SpaceSelector],
    ) -> Result<Vec<SpaceSelector>> {
        let mut checked = Vec::new();
        for target in targets {
            let id = match self.home_elsewhere(daemon, target).await? {
                Some((_, listed)) => {
                    let id = listed.space.id;
                    let reached = (daemon.hub()).reaches_elsewhere(caller, &id, Question::Read);
                    ensure!(reached.await?, unreached_worktree(&listed.space.name));
                    id
                }
                None => self.check_read_here(daemon, caller, target).await?,
            };
            checked.push(SpaceSelector::id(&id));
        }
        Ok(checked)
    }

    async fn check_read_here(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        target: &SpaceSelector,
    ) -> Result<SpaceId> {
        let workspace = self.readable_worktree(daemon, target).await?;
        let message = unreached_worktree(&workspace.label());
        let worktree = &workspace.repository.worktree.id;
        (daemon.coordination())
            .ensure_worktree(
                daemon.coordination_daemon(),
                caller,
                worktree,
                Question::Read,
                message,
            )
            .await?;
        Ok(workspace.id)
    }

    /// The machine a space this machine lacks runs on, which keeps its
    /// worktree; none for a space here, or one the hub, or a hub that cannot
    /// be asked, lists nowhere, which this machine then refuses as missing.
    async fn home_elsewhere(
        &self,
        daemon: &dyn Daemon,
        target: &SpaceSelector,
    ) -> Result<Option<(Member, Listed)>> {
        if self.held_space_id(target).await?.is_some() {
            return Ok(None);
        }
        let Ok(found) = daemon.hub().machine_of(target).await else {
            return Ok(None);
        };
        Ok(found.filter(|(_, listed)| !listed.space.pooled))
    }

    /// A target removed or reserved since is left out with a warning instead of
    /// failing the recorded start, as its removal a moment later would end the
    /// reading and keep the reader. One on another machine is read through
    /// this machine's replica of its worktree.
    pub async fn read_for_start(
        &self,
        daemon: &Arc<dyn Daemon>,
        reader: &SpaceId,
        targets: &[SpaceSelector],
        caller: &Caller,
    ) -> (Option<Vec<WorktreeAccess>>, Vec<String>) {
        let (mut read, mut warnings) = (None, Vec::new());
        for target in targets {
            match self.read_target(daemon, reader, target, caller).await {
                Ok(now) => read = Some(now),
                Err(error) => warnings.push(format!(
                    "the space does not read the worktree of {target}: {error:#}"
                )),
            }
        }
        (read, warnings)
    }

    /// Reads each target here, or through this machine's replica of a
    /// worktree another machine keeps, failing on the first it cannot read.
    pub(crate) async fn read_all(
        &self,
        daemon: &Arc<dyn Daemon>,
        reader: &SpaceId,
        targets: &[SpaceSelector],
        caller: &Caller,
    ) -> Result<Vec<WorktreeAccess>> {
        for target in targets {
            self.read_target(daemon, reader, target, caller).await?;
        }
        Ok(records::of(&self.store.state(), reader))
    }

    async fn read_target(
        &self,
        daemon: &Arc<dyn Daemon>,
        reader: &SpaceId,
        target: &SpaceSelector,
        caller: &Caller,
    ) -> Result<Vec<WorktreeAccess>> {
        let Some((home, _)) = self.home_elsewhere(&**daemon, target).await? else {
            return self
                .read(&**daemon, reader, std::slice::from_ref(target))
                .await;
        };
        (self.read_replica(daemon, reader, (target, &home), caller)).await?;
        Ok(records::of(&self.store.state(), reader))
    }

    pub async fn readers(&self, worktree: &WorktreeId) -> Result<Vec<SpaceRef>> {
        Ok(records::readers(&self.store.state(), worktree))
    }

    pub async fn worktree_number(&self, worktree: &WorktreeId) -> Result<WorktreeNumber> {
        let worktree = worktree.clone();
        crate::store::spaces::worktree_number(&self.store.state(), &worktree)
            .context("no such worktree here")
    }

    pub fn worktree_accesses(&self, worktree: &WorktreeId) -> Vec<SpaceAccess> {
        records::accessors(&self.store.state(), worktree)
    }

    pub async fn read_spaces(&self, reader: &SpaceId) -> Result<Vec<SpaceId>> {
        let state = self.store.state();
        let read = records::worktree_ids(&state, reader, Access::Read);
        Ok((read.iter())
            .flat_map(|worktree| records::space_ids(&state, worktree, Access::Write))
            .collect())
    }

    pub async fn readable_worktree(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Workspace> {
        let workspace = self.workspace(selector).await?;
        self.verify_readable(daemon, &workspace).await?;
        Ok(workspace)
    }

    pub(crate) async fn readable_by_id(
        &self,
        daemon: &dyn Daemon,
        worktree: &WorktreeId,
    ) -> Result<Workspace> {
        let acting = records::acting_in(&self.store.state(), worktree, None)
            .with_context(|| format!("no space has access to worktree {worktree}"))?;
        let workspace = self.workspace_in(&acting, worktree).await?;
        self.verify_readable(daemon, &workspace).await?;
        Ok(workspace)
    }

    async fn verify_readable(&self, daemon: &dyn Daemon, workspace: &Workspace) -> Result<()> {
        ensure!(
            workspace.state == crate::state::WorkspaceState::Ready,
            "workspace {} is {}, and only a ready worktree is read",
            workspace.name,
            workspace.state
        );
        let path = &workspace.path;
        ensure!(
            self.file_access
                .checked(&self.notifications, path, off_runtime::is_dir(path))
                .await?,
            "the worktree of workspace {} is missing at {}",
            workspace.name,
            path.display()
        );
        self.file_access
            .checked(
                &self.notifications,
                path,
                self.verify_worktree(daemon, workspace),
            )
            .await
    }
}

#[cfg(test)]
mod tests;
