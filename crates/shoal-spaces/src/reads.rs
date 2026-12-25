use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, ensure};
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    accesses::records,
    fsutil::off_runtime,
    model::{Access, Reads, SpaceRef, Workspace, WorktreeAccess},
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
            checked.push(SpaceSelector::id(&workspace.id));
        }
        Ok(checked)
    }

    /// A target removed or reserved since is left out with a warning instead of
    /// failing the recorded start, as its removal a moment later would end the
    /// reading and keep the reader.
    pub async fn read_for_start(
        &self,
        daemon: &dyn Daemon,
        reader: &SpaceId,
        targets: &[SpaceSelector],
    ) -> (Option<Vec<WorktreeAccess>>, Vec<String>) {
        let (mut read, mut warnings) = (None, Vec::new());
        for target in targets {
            match self
                .read(daemon, reader, std::slice::from_ref(target))
                .await
            {
                Ok(now) => read = Some(now),
                Err(error) => warnings.push(format!(
                    "the space does not read the worktree of {target}: {error:#}"
                )),
            }
        }
        (read, warnings)
    }

    /// Refuses a target by the name given: the caller may reach the reader but
    /// not the target, so the refusal tells nothing of a space the reader does
    /// not read.
    pub async fn unread(
        &self,
        reader: &SpaceId,
        targets: &[SpaceSelector],
    ) -> Result<Vec<WorktreeAccess>> {
        let mut named = Vec::new();
        for target in targets {
            let id = self.space(target).await.ok().map(|space| space.id);
            named.push((target.to_string(), id));
        }
        let reader = reader.to_owned();
        self.store
            .write(move |tx| {
                let state = tx.state();
                let mut ending = Vec::new();
                for (target, id) in &named {
                    let read = (id.iter()).flat_map(|id| records::read_from(&state, &reader, id));
                    let before = ending.len();
                    ending.extend(read);
                    ensure!(
                        ending.len() > before,
                        "this space does not read the worktree of space {target}"
                    );
                }
                for worktree in &ending {
                    records::end(tx, &reader, worktree);
                }
                Ok(records::of(&tx.state(), &reader))
            })
            .await
    }

    pub async fn reads_of(&self, reader: &SpaceId) -> Result<Reads> {
        let reader = Box::new(self.space_by_id(reader).await?);
        Ok(Reads { reader })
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

    pub(crate) async fn verify_worktree_by_id(
        &self,
        daemon: &dyn Daemon,
        worktree: &WorktreeId,
    ) -> Result<()> {
        let acting = records::acting_in(&self.store.state(), worktree, None)
            .with_context(|| format!("no space has access to worktree {worktree}"))?;
        let workspace = self.workspace_in(&acting, worktree).await?;
        self.verify_readable(daemon, &workspace).await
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
