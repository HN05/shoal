use std::sync::Arc;

use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, bail, ensure};
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::{Member, directory::Listed};
use shoal_protocol::launches::Launch;
use shoal_protocol::model::WorktreeSelector;
use shoal_protocol::space_names::SpaceSelector;

use crate::refusal::{Reason, Refusal};
use crate::replicas::Whereabouts;
use crate::{
    accesses::records,
    fsutil::off_runtime,
    model::{Access, SpaceRef, Workspace, WorktreeAccess},
    scope::{Caller, unreached_worktree},
};
use shoal_daemon_base::callers::reach::worktrees::SpaceAccess;
use shoal_ids::worktree_ids::{WorktreeId, WorktreeNumber};

/// The worktrees a start reads: those of the spaces it names and those it
/// names themselves.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartReads {
    spaces: Vec<SpaceSelector>,
    worktrees: Vec<WorktreeSelector>,
}

impl StartReads {
    pub fn of(launch: &Launch) -> Self {
        Self {
            spaces: launch.reads.clone(),
            worktrees: launch.read_worktrees.clone(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.spaces.is_empty() && self.worktrees.is_empty()
    }
}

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
        reads: &StartReads,
    ) -> Result<StartReads> {
        let mut checked = Vec::new();
        for target in &reads.spaces {
            let id = match self.home_elsewhere(daemon, target).await? {
                Some((machine, listed)) => {
                    let id = listed.space.id;
                    let reached = (daemon.hub()).reaches_elsewhere(caller, &id, Question::Read);
                    ensure!(reached.await?, unreached_worktree(&listed.space.name));
                    // Only its machine names the worktree a replica here holds.
                    let read = format!("the space {} runs on", listed.space.name);
                    ensure!(machine.connected, offline_home(&read, &machine));
                    id
                }
                None => self.check_read_here(daemon, caller, target).await?,
            };
            checked.push(SpaceSelector::id(&id));
        }
        for worktree in &reads.worktrees {
            self.check_read_worktree(daemon, caller, worktree).await?;
        }
        Ok(StartReads {
            spaces: checked,
            worktrees: reads.worktrees.clone(),
        })
    }

    /// The home decides the access to a worktree elsewhere, which is read
    /// through this machine's replica that only the home makes. The access is
    /// checked first, so no refusal tells a caller without it where the home
    /// is.
    async fn check_read_worktree(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        worktree: &WorktreeSelector,
    ) -> Result<()> {
        let Whereabouts::Elsewhere(elsewhere) = self.locate_worktree(daemon, worktree).await?
        else {
            return (self.check_home_access(daemon, caller, worktree, Access::Read)).await;
        };
        let home = crate::replicas::joined_machine(daemon, &elsewhere.home).await?;
        (self.check_home_gives(daemon, caller, (&elsewhere, &home), Access::Read)).await?;
        if elsewhere.replica.is_some() {
            return Ok(());
        }
        let read = format!("this machine has no replica of the worktree {worktree}, whose home is");
        ensure!(home.connected, offline_home(&read, &home));
        Ok(())
    }

    pub(crate) async fn check_read_here(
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
        reads: &StartReads,
        caller: &Caller,
    ) -> (Option<Vec<WorktreeAccess>>, Vec<String>) {
        let mut warnings = Vec::new();
        for target in &reads.spaces {
            if let Err(error) = self.read_target(daemon, reader, target, caller).await {
                warnings.push(format!(
                    "the space does not read the worktree of {target}: {error:#}"
                ));
            }
        }
        for worktree in &reads.worktrees {
            if let Err(error) = self.read_worktree(daemon, reader, worktree, caller).await {
                warnings.push(format!("the space does not read {worktree}: {error:#}"));
            }
        }
        let read = (!reads.is_empty()).then(|| records::of(&self.store.state(), reader));
        (read, warnings)
    }

    /// Reads each target here, or through this machine's replica of a
    /// worktree another machine keeps, failing on the first it cannot read.
    pub(crate) async fn read_all(
        &self,
        daemon: &Arc<dyn Daemon>,
        reader: &SpaceId,
        reads: &StartReads,
        caller: &Caller,
    ) -> Result<Vec<WorktreeAccess>> {
        for target in &reads.spaces {
            self.read_target(daemon, reader, target, caller).await?;
        }
        for worktree in &reads.worktrees {
            self.read_worktree(daemon, reader, worktree, caller).await?;
        }
        Ok(records::of(&self.store.state(), reader))
    }

    /// Keeps the access `reader` has, with its hold, and refuses a worktree
    /// it writes, as reading the worktree of a space does.
    async fn read_worktree(
        &self,
        daemon: &Arc<dyn Daemon>,
        reader: &SpaceId,
        worktree: &WorktreeSelector,
        caller: &Caller,
    ) -> Result<()> {
        let found = self.locate_worktree(&**daemon, worktree).await?;
        match records::access(&self.store.state(), reader, found.worktree()) {
            Some(Access::Write) => bail!("this space writes {worktree} already"),
            Some(Access::Read) => return Ok(()),
            None => {}
        }
        let reading = (Access::Read, None);
        self.share_worktree(daemon, reader, worktree, reading, caller)
            .await
            .map(drop)
    }

    async fn read_target(
        &self,
        daemon: &Arc<dyn Daemon>,
        reader: &SpaceId,
        target: &SpaceSelector,
        caller: &Caller,
    ) -> Result<()> {
        match self.home_elsewhere(&**daemon, target).await? {
            Some((home, _)) => self
                .read_replica(daemon, reader, (target, &home), caller)
                .await
                .map(drop),
            None => self
                .read(&**daemon, reader, std::slice::from_ref(target))
                .await
                .map(drop),
        }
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

/// The start never reached that machine, so a caller whose placement
/// chose this one places the start again.
fn offline_home(read: &str, home: &Member) -> anyhow::Error {
    let message = format!(
        "{read} machine {}, which is not connected; run this once it is back",
        home.name
    );
    Refusal::new(Reason::DroppedOut, message).into()
}

#[cfg(test)]
mod tests;
