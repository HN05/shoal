//! What the repositories need of the rest of the daemon, one interface per
//! capability of the subsystem that provides it.
use shoal_store::Write;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::Result;
use futures_util::future::BoxFuture;
use rusqlite::Connection;
use shoal_core::shoal_dirs::ShoalDir;
use shoal_daemon_base::notifications::Coordinators;
use shoal_daemon_base::root_moves::{OutsideChat, Running};
use shoal_daemon_base::run_usage::RunUsage;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_interface_derive::interface;
use shoal_protocol::{
    model::{Repository, RepositoryRemoval, Space, SyncedRepository, Workspace},
    space_names::SpaceSelector,
    state::WorkspaceState,
};
use shoal_refs::BranchName;
use tokio::sync::watch;

/// The rest of the daemon, which each operation that reaches beyond the
/// repositories takes, as one interface per capability.
pub trait Daemon: Send + Sync {
    fn spaces(&self) -> &dyn Spaces;
    fn removals(&self) -> &dyn Removals;
    fn worktrees(&self) -> &dyn Worktrees;
    fn outside_chats(&self) -> &dyn OutsideChats;
    fn imports(&self) -> &dyn Imports;
    fn followers(&self) -> &dyn Followers;
    fn reviews(&self) -> &dyn Reviews;
    fn gate(&self) -> &dyn Gate;
    fn runner(&self) -> &dyn Runner;
    fn kept_files(&self) -> &dyn KeptFiles;
    fn agents(&self) -> &dyn Agents;
    fn branches(&self) -> &dyn Branches;
    fn host(&self) -> &dyn Host;
    fn queue(&self) -> &dyn Queue;
    fn coordinators(&self) -> &dyn Coordinators;
}

/// The spaces whose settings the repositories' layers resolve.
#[interface]
pub trait Spaces: Send + Sync {
    /// The workspace or chat `selector` names, by ID or name.
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>>;

    /// The workspace or chat with the ID `id`, while it exists.
    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>>;
}

/// The removals of the spaces a repository's removal takes.
#[interface]
pub trait Removals: Send + Sync {
    /// Refuse a workspace its repository's removal cannot take: one busy or
    /// whose worktree is not verifiably its own.
    fn ensure_removable_workspace<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<()>>;

    /// Remove the space `id` as its repository's removal does.
    fn remove_for_repository<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    /// Run `work`, a repository's removal, while no converted space's agent
    /// is handed over to its new place.
    fn hold_handovers<'a>(
        &'a self,
        work: BoxFuture<'a, Result<Option<RepositoryRemoval>>>,
    ) -> BoxFuture<'a, Result<Option<RepositoryRemoval>>>;
}

/// The worktrees of the workspaces a move of their repository's directory
/// carries along.
#[interface]
pub trait Worktrees: Send + Sync {
    /// Refuse a workspace its repository's move cannot take: one whose
    /// worktree is not verifiably its own, or was moved.
    fn ensure_movable_workspace<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<()>>;

    /// Verify that `workspace`, whose repository's directory moved, still
    /// owns its worktree, and record its admin directory there.
    fn record_moved_worktree<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<()>>;
}

/// The chats without a repository, whose files a move of `root_dir` carries
/// along.
#[interface]
pub trait OutsideChats: Send + Sync {
    /// The directories in `root` that keep the files of the chats without a
    /// repository, which a move of `root_dir` takes from it.
    fn outside_dirs(&self, root: &Path) -> Vec<PathBuf>;

    /// The chats without a repository whose files or records a move to
    /// `root_dir`, which names or links to `destination`, changes, refusing
    /// one that runs unless `running` has the caller stop it first.
    fn outside_chats_moving<'a>(
        &'a self,
        root_dir: &'a Path,
        destination: &'a Path,
        running: Running,
    ) -> BoxFuture<'a, Result<Vec<OutsideChat>>>;

    /// Move the files of `chats` into `destination`, which `root_dir` names
    /// or links to once the move is done, and record that each runs there.
    fn move_outside_chats<'a>(
        &'a self,
        chats: Vec<OutsideChat>,
        root_dir: &'a Path,
        destination: &'a Path,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The imports of packages of spaces, which read into a repository's
/// directories.
#[interface]
pub trait Imports: Send + Sync {
    /// Refuse while an import reads a package into `imports`.
    fn ensure_no_import_in(&self, imports: ShoalDir) -> BoxFuture<'_, Result<()>>;
}

/// Those who follow a repository's local config, such as the runner.
#[interface]
pub trait Followers: Send + Sync {
    /// Tell them that a local config changed.
    fn local_config_changed(&self);
}

/// The local reviews, which run in a repository's directories.
#[interface]
pub trait Reviews: Send + Sync {
    /// Refuse while a review runs or waits in the repository `id`.
    fn ensure_no_reviews_in<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<()>>;

    /// Stop the reviews running or queued in the repository `id`.
    fn stop_reviews<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, ()>;

    /// Refuse while a review's run left processes in the repository `id`.
    fn ensure_no_review_runs_left<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<()>>;
}

/// The gate agent, whose runs work in a repository's directories.
#[interface]
pub trait Gate: Send + Sync {
    /// Refuse while a gate run works in the repository `id`.
    fn ensure_no_gate_runs_in<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<()>>;
}

/// The CI runner, which keeps a runner per repository.
#[interface]
pub trait Runner: Send + Sync {
    /// Delete the runner of the removed `repo`.
    fn delete_runner_of_removed<'a>(&'a self, repo: &'a Repository) -> BoxFuture<'a, Result<()>>;
}

/// The files other subsystems keep in a repository's directory, which its
/// removal deletes.
#[interface]
pub trait KeptFiles: Send + Sync {
    /// Delete the files other subsystems keep in `repo`'s directory: its
    /// proposals', imported sessions' and spaces' kept files.
    fn delete_kept_files<'a>(&'a self, repo: &'a Repository) -> BoxFuture<'a, Result<()>>;
}

/// The agents' tools, whose configs trust a repository's paths.
#[interface]
pub trait Agents: Send + Sync {
    /// Drop the trust entries for `repo` and its workspaces at `paths`,
    /// which go with it; whether the agents' configs were read, which
    /// the removal then forgets.
    fn trust_removed<'a>(
        &'a self,
        repo: &'a Repository,
        paths: Vec<PathBuf>,
    ) -> BoxFuture<'a, bool>;

    /// Carry the trust entries for `repo`'s paths that moved, each with the
    /// path it has now.
    fn trust_moved<'a>(
        &'a self,
        repo: &'a Repository,
        moves: Vec<(PathBuf, PathBuf)>,
    ) -> BoxFuture<'a, ()>;

    /// Forget the config locations `repo`'s agents ran with.
    fn forget_agent_environments<'a>(&'a self, repo: &'a Repository) -> BoxFuture<'a, ()>;
}

/// The default branch of a checkout, which its syncs fetch and fast-forward
/// as a refresh of a branch does.
#[interface]
pub trait Branches: Send + Sync {
    /// Fetch the remotes the default branch of `repo` follows; returns the
    /// default branch. The caller holds the repository's fetch gate.
    fn fetch_default_remotes<'a>(
        &'a self,
        repo: &'a Repository,
    ) -> BoxFuture<'a, Result<BranchName>>;

    /// Fast-forward the local `default` branch of `repo` to its upstream as
    /// fetched. The caller holds the repository's Git gate.
    fn fast_forward_default<'a>(
        &'a self,
        repo: &'a Repository,
        default: &'a BranchName,
    ) -> BoxFuture<'a, Result<SyncedRepository>>;
}

/// The host the daemon runs on.
#[interface]
pub trait Host: Send + Sync {
    /// Whether memory and the disks of `paths` are clear of their overload
    /// warning thresholds, so a seed build or spare adds no load to a
    /// strained host. A failed reading defers it.
    fn clear_of_overload(&self, paths: &[&Path]) -> bool;
}

/// The agent queue, which admits seed builds beside agents.
#[interface]
pub trait Queue: Send + Sync {
    /// Ask the agent queue to admit a build of the seed of `repository` at
    /// the memory its earlier builds estimate, once readings are healthy
    /// too `after_stop`. The admission ends when the returned value drops.
    fn admit_seed_build<'a>(
        &'a self,
        repository: &'a RepositoryId,
        after_stop: bool,
    ) -> BoxFuture<'a, Result<Box<dyn SeedAdmission + 'a>>>;
}

/// A seed build's admission in the agent queue, which it holds while it
/// lives.
pub trait SeedAdmission: Send + Sync {
    /// Resolves once the build may run.
    fn admitted(&mut self) -> BoxFuture<'_, ()>;

    /// Set once protection stopped the build.
    fn stopped(&self) -> watch::Receiver<bool>;

    /// The build holds `memory` bytes now.
    fn using(&self, memory: u64);

    /// The build's step runs as the process group `group`, whose processes
    /// take the build's place in the kernel's OOM scores; none once the
    /// step ended, whose group ID another group may then take.
    fn runs_in(&self, group: Option<u32>);

    /// Keep the build's `run` for the next build's estimate, which a
    /// failure only logs.
    fn ran(&self, run: RunUsage) -> BoxFuture<'_, ()>;
}

/// The records of other subsystems the repositories read and write in
/// their own transactions, one interface per subsystem.
pub trait Records: Send + Sync {
    fn spaces(&self) -> &dyn SpaceRecords;
    fn leases(&self) -> &dyn LeaseRecords;
    fn uses(&self) -> &dyn UseRecords;
}

/// The spaces' records.
#[interface]
pub trait SpaceRecords: Send + Sync {
    /// Every workspace, by name.
    fn workspaces(&self, db: &Connection) -> Result<Vec<Workspace>>;

    /// How many spaces the removal of the space `id` takes before it.
    fn removal_depth(&self, db: &Connection, id: &SpaceId) -> Result<u32>;

    /// Mark the workspaces of the repository `id`, whose directory moves,
    /// as reconciling.
    fn reconcile_workspaces(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()>;

    /// Return the workspace `id` to `state`, which it had before its
    /// repository's directory moved, dropping an error a restart recorded
    /// meanwhile once it is ready.
    fn restore_workspace_state(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        state: WorkspaceState,
    ) -> Result<()>;
}

/// The leases' records, whose resources may borrow a repository's checkout.
#[interface]
pub trait LeaseRecords: Send + Sync {
    /// Refuse while another repository's workspace borrows the checkout of
    /// the repository `id` as a resource.
    fn ensure_no_external_leases(&self, db: &Connection, id: &RepositoryId) -> Result<()>;

    /// Forget the resource pools of the repository `id`, which goes.
    fn forget_repository_pools(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()>;
}

/// What every other subsystem records of a repository: its use, and the
/// paths inside its directory.
#[interface]
pub trait UseRecords: Send + Sync {
    /// Whether anything recorded still uses the repository `id`: a space,
    /// a queued agent, a pending issue proposal, a kept branch, a job
    /// waiting to rerun, an unexpired checkpoint, removal record or removed
    /// space's files, or a resource another repository's workspace borrows.
    fn repository_in_use(&self, db: &Connection, id: &RepositoryId) -> Result<bool>;

    /// What other subsystems record of the use of the repository `id`,
    /// which decides whether its directory may move.
    fn repository_activity(&self, db: &Connection, id: &RepositoryId) -> Result<Activity>;

    /// Point the records of the repository `id` other subsystems keep
    /// inside `source`, its directory that moved, at `destination`.
    fn rebase_paths(
        &self,
        tx: &Write<'_>,
        id: &RepositoryId,
        source: &Path,
        destination: &Path,
    ) -> Result<()>;
}

/// What other subsystems record of a repository's use.
pub struct Activity {
    /// A lease handed its checkout to a caller.
    pub checkout_leased: bool,
    /// A chat runs in it.
    pub chats: bool,
    /// An agent launch, or a CI job other than one waiting for the runner,
    /// is queued for it.
    pub launches: bool,
    /// The state of each of its workspaces.
    pub workspace_states: BTreeMap<SpaceId, WorkspaceState>,
}
