use crate::Spaces;
use crate::daemon::Daemon;
use shoal_ids::space_ids::SpaceId;
use std::path::PathBuf;

use anyhow::{Result, ensure};

use crate::{
    fsutil::off_runtime,
    model::{self, Workspace},
    process::{
        described,
        identity::{
            self, Identity,
            spaces::{Space, Untracked},
        },
    },
    state::WorkspaceState,
    {events::StoppedProcess, store, workspace::ownership::CommonDir},
};
use shoal_protocol::events::COMMAND_LIMIT;
pub use shoal_protocol::processes::{Selection, Stopped};
use shoal_protocol::space_names::SpaceSelector;

trait SelectionExt {
    fn takes(self, process: &Untracked) -> bool;
}

impl SelectionExt for Selection {
    fn takes(self, process: &Untracked) -> bool {
        match self {
            Self::Processes => true,
            Self::Leftovers => process.leftover,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorktreeTies {
    None,
    Programs,
    All,
}

impl WorktreeTies {
    pub fn when(verified: bool) -> Self {
        if verified { Self::All } else { Self::None }
    }
}

/// Stopping a parent detaches the processes it started, which may start others
/// meanwhile. Each round stops what the one before it left.
const ROUNDS: usize = 3;

impl Spaces {
    /// None of these outlives removal: servers hooks or apps started, scripts a
    /// recording left, and agents Shoal did not start under a wrapper.
    pub async fn stop_removed_processes(
        &self,
        daemon: &dyn Daemon,
        space: &model::Space,
        ties: WorktreeTies,
        common_dir: Option<&CommonDir>,
    ) -> Result<()> {
        if let Some(workspace) = space.to_workspace()
            && ties != WorktreeTies::None
        {
            self.verify_removed_worktree_with(daemon, &workspace, common_dir)
                .await?;
        }
        let space = self.space_ties(daemon, space, ties).await?;
        self.stop_untracked(space, Selection::Processes, Vec::new())
            .await?;
        Ok(())
    }

    pub async fn stop_worktree_processes(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        ties: WorktreeTies,
        common_dir: Option<&CommonDir>,
    ) -> Result<()> {
        if ties != WorktreeTies::None {
            self.verify_removed_worktree_with(daemon, workspace, common_dir)
                .await?;
        }
        let worktree = worktree_ties(&workspace.path, ties);
        self.stop_untracked(worktree, Selection::Processes, Vec::new())
            .await?;
        Ok(())
    }

    pub async fn stop_space_processes(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        selection: Selection,
        requester: Option<u32>,
    ) -> Result<Stopped> {
        let requester = requester_identity(requester);
        let space = self.space(selector).await?;
        let first = std::future::ready(Ok(()));
        let stopped =
            (self.stop_space_untracked_after(daemon, &space, selection, requester, first)).await?;
        Ok(Stopped {
            space: space.name.clone(),
            processes: stopped.len(),
        })
    }

    pub async fn stop_space_untracked_after(
        &self,
        daemon: &dyn Daemon,
        space: &model::Space,
        selection: Selection,
        requester: Option<Identity>,
        first: impl Future<Output = Result<()>>,
    ) -> Result<Vec<StoppedProcess>> {
        let spared = spared(daemon, requester);
        if let Some(workspace) = space.to_workspace() {
            return (self
                .stop_workspace_untracked_after(daemon, &workspace, selection, spared, first))
            .await;
        }
        first.await?;
        let ties = self.space_ties(daemon, space, WorktreeTies::None).await?;
        self.stop_untracked(ties, selection, spared).await
    }

    /// Runs under a reserved lifecycle, so no execution registers between
    /// reading the tracked processes and signalling: its processes would count
    /// as untracked.
    async fn stop_workspace_untracked_after(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        selection: Selection,
        spared: Vec<Identity>,
        first: impl Future<Output = Result<()>>,
    ) -> Result<Vec<StoppedProcess>> {
        if workspace.preparation_waits.is_some() {
            return Ok(Vec::new());
        }
        let reserved = self
            .reserve_lifecycle(&workspace.id, WorkspaceState::Stopping)
            .await?;
        let stopped = async {
            first.await?;
            (self.stop_reserved_untracked(daemon, workspace, selection, spared)).await
        }
        .await;
        (self.release_lifecycle(reserved, workspace.error.clone())).await?;
        stopped
    }

    /// The caller reserved the workspace's lifecycle.
    async fn stop_reserved_untracked(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        selection: Selection,
        spared: Vec<Identity>,
    ) -> Result<Vec<StoppedProcess>> {
        let verified = off_runtime::is_dir(&workspace.path).await?
            && self.verify_worktree(daemon, workspace).await.is_ok();
        let space = crate::model::Space::from(workspace.clone());
        let space = self
            .space_ties(daemon, &space, WorktreeTies::when(verified))
            .await?;
        self.stop_untracked(space, selection, spared).await
    }

    pub async fn space_ties(
        &self,
        daemon: &dyn Daemon,
        space: &crate::model::Space,
        ties: WorktreeTies,
    ) -> Result<Space> {
        let worktree = space.worktree().map(|workspace| workspace.path.clone());
        let mut directories: Vec<PathBuf> = (worktree.clone())
            .filter(|_| ties == WorktreeTies::All)
            .into_iter()
            .collect();
        let layout = self.space_tmp_layout(daemon, space).await?;
        directories.extend(layout.and_then(|layout| layout.existing(&space.id)));
        Ok(Space {
            id: space.id.to_owned(),
            directories,
            programs: worktree.filter(|_| ties != WorktreeTies::None),
        })
    }

    async fn tracked_processes(&self) -> Result<Vec<Identity>> {
        let executions = store::all_executions(&self.store.state())?;
        let mut tracked: Vec<Identity> = executions
            .into_iter()
            .flat_map(|execution| [execution.wrapper, execution.child])
            .flatten()
            .collect();
        tracked.extend(identity::capture(std::process::id())?);
        Ok(tracked)
    }

    /// The processes of `spaces` that neither an execution nor `spared`
    /// holds.
    pub async fn untracked_processes(
        &self,
        spaces: Vec<Space>,
        spared: Vec<Identity>,
    ) -> Result<std::collections::HashMap<SpaceId, Vec<Untracked>>> {
        let mut tracked = self.tracked_processes().await?;
        tracked.extend(spared);
        self.inventories.survey(spaces, tracked).await
    }

    /// Each process is checked against its identity before every signal.
    pub async fn stop_untracked(
        &self,
        space: Space,
        selection: Selection,
        spared: Vec<Identity>,
    ) -> Result<Vec<StoppedProcess>> {
        let mut stopped = Vec::new();
        for _ in 0..ROUNDS {
            let targets = self.selected(&space, selection, spared.clone()).await?;
            if targets.is_empty() {
                return Ok(stopped);
            }
            let described = described::describe(&pids_of(&targets))?;
            stop(&targets).await?;
            stopped.extend(as_stopped(&targets, described));
        }
        let remaining = self.selected(&space, selection, spared).await?;
        ensure!(
            remaining.is_empty(),
            "processes survived stopping: {}; stop them yourself, then retry",
            pids(&remaining)
        );
        Ok(stopped)
    }

    async fn selected(
        &self,
        space: &Space,
        selection: Selection,
        spared: Vec<Identity>,
    ) -> Result<Vec<Identity>> {
        let mut found = self
            .untracked_processes(vec![space.clone()], spared)
            .await?;
        Ok(found
            .remove(&space.id)
            .unwrap_or_default()
            .into_iter()
            .filter(|process| selection.takes(process))
            .map(|process| process.identity)
            .collect())
    }
}

/// Uses an identity no process carries, so no space's own processes are among
/// them.
fn worktree_ties(path: &std::path::Path, ties: WorktreeTies) -> Space {
    Space {
        id: SpaceId::generate(),
        directories: (ties == WorktreeTies::All)
            .then(|| path.to_owned())
            .into_iter()
            .collect(),
        programs: (ties != WorktreeTies::None).then(|| path.to_owned()),
    }
}

async fn stop(targets: &[Identity]) -> Result<()> {
    let Err(error) = identity::stop_verified(targets).await else {
        return Ok(());
    };
    let survivors: Vec<&Identity> = targets
        .iter()
        .filter(|process| identity::alive(process).unwrap_or(true))
        .collect();
    ensure!(
        survivors.is_empty(),
        "{error:#}; these processes did not stop: {}",
        pids(survivors)
    );
    Err(error)
}

fn as_stopped(
    targets: &[Identity],
    mut described: std::collections::HashMap<u32, described::Description>,
) -> Vec<StoppedProcess> {
    targets
        .iter()
        .filter_map(|process| {
            let description = described.remove(&process.pid)?;
            Some(StoppedProcess {
                pid: process.pid,
                command: description.command.chars().take(COMMAND_LIMIT).collect(),
            })
        })
        .collect()
}

fn pids_of(processes: &[Identity]) -> Vec<u32> {
    processes.iter().map(|process| process.pid).collect()
}

fn pids<'a>(processes: impl IntoIterator<Item = &'a Identity>) -> String {
    processes
        .into_iter()
        .map(|process| process.pid.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// What a stop of a space's untracked processes, other than removal's,
/// leaves alone: the process that asks, and the runners of handed runs,
/// which end with their runs.
fn spared(daemon: &dyn Daemon, requester: Option<Identity>) -> Vec<Identity> {
    let mut spared = daemon.queue().handed_runners();
    spared.extend(requester);
    spared
}

fn requester_identity(pid: Option<u32>) -> Option<Identity> {
    pid.and_then(|pid| identity::capture(pid).ok().flatten())
}

#[cfg(test)]
mod tests;
