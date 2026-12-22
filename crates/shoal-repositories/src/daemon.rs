//! What the repositories need of the rest of the daemon, one interface per
//! capability of the subsystem that provides it.
use shoal_store::{Read, State, Write};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::process::usage::TreeUsage;
use shoal_core::shoal_dirs::ShoalDir;
use shoal_curves::Cpu;
use shoal_daemon_base::containers::{JobRuntime, RuntimeAnswer, WorkspaceContainerJobs};
use shoal_daemon_base::notifications::Coordinators;
use shoal_daemon_base::root_moves::{OutsideChat, Running};
use shoal_daemon_base::run_usage::RunUsage;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_interface_derive::interface;
use shoal_protocol::runs::Tokens;
use shoal_protocol::{
    model::{Repository, RepositoryRemoval, Space, SyncedRepository, Workspace},
    scope_tokens::ScopeToken,
    space_names::SpaceSelector,
    state::WorkspaceState,
};
use shoal_refs::BranchName;
use shoal_store::lifecycle::Reservation;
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
    fn gate(&self) -> &dyn Gate;
    fn runner(&self) -> &dyn Runner;
    fn job_workspaces(&self) -> &dyn JobWorkspaces;
    fn links(&self) -> &dyn Links;
    fn imported_sessions(&self) -> &dyn ImportedSessions;
    fn space_files(&self) -> &dyn SpaceFiles;
    fn agents(&self) -> &dyn Agents;
    fn branches(&self) -> &dyn Branches;
    fn host(&self) -> &dyn Host;
    fn containers(&self) -> &dyn Containers;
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
    fn reserve_lifecycle<'a>(
        &'a self,
        id: &'a SpaceId,
        state: WorkspaceState,
    ) -> BoxFuture<'a, Result<Reservation>>;

    fn release_lifecycle(
        &self,
        reservation: Reservation,
        error: Option<String>,
    ) -> BoxFuture<'_, Result<()>>;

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
    fn repository_config_changed(&self);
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

/// The CI runner's jobs that run their steps in their workspace's
/// containers, as a `[shoal, docker]` job does.
#[interface]
pub trait JobWorkspaces: Send + Sync {
    /// Whether this machine's runner runs such jobs of `repository`.
    fn runs_workspace_containers<'a>(
        &'a self,
        repository: &'a RepositoryId,
    ) -> BoxFuture<'a, WorkspaceContainerJobs>;

    /// Whether the CI job the workspace `id` was made for is such a job.
    fn job_in_workspace_containers(&self, id: &SpaceId) -> bool;
}

/// The links' proposals, which keep files in a repository's directory.
#[interface]
pub trait Links: Send + Sync {
    /// Delete the files the proposals of `repo` keep.
    fn delete_proposal_files<'a>(&'a self, repo: &'a Repository) -> BoxFuture<'a, Result<()>>;
}

/// The agents' sessions imported into a repository's directory.
#[interface]
pub trait ImportedSessions: Send + Sync {
    /// Delete the sessions imported into `repo`'s directory.
    fn remove_imported_sessions<'a>(&'a self, repo: &'a Repository) -> BoxFuture<'a, Result<()>>;
}

/// The files spaces keep in a repository's directory.
#[interface]
pub trait SpaceFiles: Send + Sync {
    /// Delete what spaces fetched into `repo`'s directory.
    fn delete_repository_fetched<'a>(&'a self, repo: &'a Repository) -> BoxFuture<'a, Result<()>>;

    /// Delete the files spaces of `repo` attached, kept in its directory.
    fn delete_repository_files<'a>(&'a self, repo: &'a Repository) -> BoxFuture<'a, Result<()>>;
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
    /// warning thresholds, so a seed's spare adds no load to a strained
    /// host. A failed reading defers it.
    fn clear_of_overload(&self, paths: &[&Path]) -> bool;
}

/// The container runtime that runs CI jobs, which runs seed builds in an
/// image too.
#[interface]
pub trait Containers: Send + Sync {
    /// The runtime that runs CI jobs' containers on this machine.
    fn job_runtime(&self) -> BoxFuture<'_, RuntimeAnswer>;

    /// The ID of `image` as `runtime` has it, or none while it lacks it.
    fn image_id<'a>(
        &'a self,
        runtime: &'a JobRuntime,
        image: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>>>;

    /// Pull `image` through `runtime`.
    fn pull_image<'a>(
        &'a self,
        runtime: &'a JobRuntime,
        image: &'a str,
    ) -> BoxFuture<'a, Result<()>>;

    /// What the container `name` on the API at `docker_host` holds and has
    /// used, or nothing while it does not run.
    fn container_usage<'a>(
        &'a self,
        docker_host: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<Option<TreeUsage>>>;

    /// Whether the kernel's OOM killer killed a process of the container
    /// `name` on the API at `docker_host`, as its state says.
    fn container_oom_killed<'a>(
        &'a self,
        docker_host: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<bool>>;

    /// Remove the container `name` on the API at `docker_host`, whether it
    /// runs or has gone.
    fn remove_container<'a>(
        &'a self,
        docker_host: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The agent queue, which admits seed builds beside agents.
#[interface]
pub trait Queue: Send + Sync {
    /// Ask the agent queue to admit a build of the seed of `repository`,
    /// whose steps run their `jobs` as a jobserver's grants allow or all at
    /// once, at the memory its earlier builds estimate, once readings are
    /// healthy too `after_stop`. The admission ends when the returned value
    /// drops.
    fn admit_seed_build<'a>(
        &'a self,
        repository: &'a RepositoryId,
        jobs: SeedJobs,
        after_stop: bool,
    ) -> BoxFuture<'a, Result<Box<dyn SeedAdmission + 'a>>>;

    /// Weigh the waiting entries again, since whether work waits for its
    /// seed's pending build changed.
    fn seed_waits_changed(&self);
}

/// How many jobs a seed build's steps run at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedJobs {
    /// As many as the jobserver's grants allow, which the queue sizes.
    Granted,
    /// As many as the build's tools choose, which no jobserver reaches, as
    /// in an image's container.
    Unbounded,
}

/// A seed build's admission in the agent queue, which it holds while it
/// lives.
pub trait SeedAdmission: Send + Sync {
    /// Resolves once the build may run.
    fn admitted(&mut self) -> BoxFuture<'_, ()>;

    /// Set once protection stopped the build.
    fn stopped(&self) -> watch::Receiver<bool>;

    /// The build holds `memory` bytes now.
    fn using(&self, memory: u64, swapped: u64, cached: u64);

    /// The build used `cpu` since its previous read, holding `memory`
    /// bytes and running `jobs`, which its curve so far records.
    fn reads(&self, memory: u64, cpu: Option<Cpu>, jobs: Option<u32>);

    /// The build's step runs as the process group `group`, whose processes
    /// take the build's place in the kernel's OOM scores; none once the
    /// step ended, whose group ID another group may then take.
    fn runs_in(&self, group: Option<u32>);

    /// Keep the build's `run` for the next build's estimate, with what its
    /// admission kept of it, which a failure only logs.
    fn ran(&self, run: RunUsage) -> BoxFuture<'_, ()>;

    /// The token the build's steps act with: that of its task space, below
    /// the system space.
    fn scope_token(&self) -> &ScopeToken;

    /// None where the daemon leaves the build's jobs to its tools.
    fn jobserver_grants(&self) -> Option<watch::Receiver<u32>>;

    fn jobserver_holds(&self, tokens: Tokens);
}

/// The records of other subsystems the repositories read and write in
/// their own transactions, one interface per subsystem.
pub trait Records: Send + Sync {
    fn spaces(&self) -> &dyn SpaceRecords;
    fn leases(&self) -> &dyn LeaseRecords;
    fn queue(&self) -> &dyn QueueRecords;
    fn approvals(&self) -> &dyn ApprovalRecords;
    fn jobs(&self) -> &dyn JobRecords;
    fn triggers(&self) -> &dyn TriggerRecords;
    fn alerts(&self) -> &dyn AlertRecords;
}

/// The spaces' records.
#[interface]
pub trait SpaceRecords: Send + Sync {
    /// Every workspace, by name.
    fn workspaces(&self, db: &Read<'_>) -> Result<Vec<Workspace>>;

    /// Every worktree, by name, whether a space works in it or only holds
    /// it: as the space working in it acts in it, else as a holder does.
    fn worktrees(&self, db: &Read<'_>) -> Result<Vec<Workspace>>;

    /// How many spaces the removal of the space `id` takes before it.
    fn removal_depth(&self, state: &State, id: &SpaceId) -> u32;

    /// Whether the repository `id` still has a space, a kept branch, or an
    /// unexpired checkpoint, removal record or removed space's files.
    fn spaces_kept(&self, state: &State, id: &RepositoryId) -> bool;

    /// Forget the removal records of the repository `id`'s spaces, with
    /// what they kept, as the repository goes.
    fn forget_removed_spaces(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()>;

    /// Whether the workspace `id` has an unfinished branch change.
    fn changing_branch(&self, state: &State, id: &SpaceId) -> bool;

    /// Whether a chat runs in the repository `id`.
    fn chats_in(&self, state: &State, id: &RepositoryId) -> bool;

    /// The state of each workspace of the repository `id`.
    fn workspace_states(
        &self,
        state: &State,
        id: &RepositoryId,
    ) -> BTreeMap<SpaceId, WorkspaceState>;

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

    /// Point the worktrees and kept files of the workspaces of the
    /// repository `id` inside `source`, its directory that moved, at
    /// `destination`.
    fn rebase_workspace_paths(
        &self,
        tx: &Write<'_>,
        id: &RepositoryId,
        source: &Path,
        destination: &Path,
    ) -> Result<()>;
}

/// The leases' records, whose resources may borrow a repository's checkout.
#[interface]
pub trait LeaseRecords: Send + Sync {
    /// Refuse while another repository's workspace borrows the checkout of
    /// the repository `id` as a resource.
    fn ensure_no_external_leases(&self, state: &State, id: &RepositoryId) -> Result<()>;

    /// Whether another repository's workspace borrows the checkout of the
    /// repository `id` as a resource.
    fn borrowed(&self, state: &State, id: &RepositoryId) -> bool;

    /// Whether a lease handed the checkout of the repository `id` to a
    /// caller.
    fn checkout_leased(&self, state: &State, id: &RepositoryId) -> bool;

    /// Forget the resource pools of the repository `id`, which goes.
    fn forget_repository_pools(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()>;
}

/// The agent queue's records.
#[interface]
pub trait QueueRecords: Send + Sync {
    /// Whether an agent or a CI job is queued for the repository `id`.
    fn queues_in(&self, state: &State, id: &RepositoryId) -> bool;

    /// Whether an agent launch, or a CI job other than one waiting for the
    /// runner, is queued for the repository `id`.
    fn queues_work_in(&self, state: &State, id: &RepositoryId) -> bool;
}

/// The approval requests' records.
#[interface]
pub trait ApprovalRecords: Send + Sync {
    /// Whether an active request, such as a pending issue proposal, is of
    /// the repository `id`.
    fn requests_in(&self, state: &State, id: &RepositoryId) -> Result<bool>;

    /// Point the files proposals keep inside `source`, a repository's
    /// directory that moved, at `destination`.
    fn rebase_proposal_files(
        &self,
        tx: &Write<'_>,
        source: &Path,
        destination: &Path,
    ) -> Result<()>;
}

/// The CI jobs' records.
#[interface]
pub trait JobRecords: Send + Sync {
    /// Whether a job of the repository `id` waits to rerun.
    fn reruns_in(&self, state: &shoal_store::State, id: &RepositoryId) -> bool;
}

/// The triggers' records.
#[interface]
pub trait TriggerRecords: Send + Sync {
    /// Forget the runtime state of the triggers of the repository `id`,
    /// which goes.
    fn forget_repository_triggers(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()>;
}

/// The alerts' records.
#[interface]
pub trait AlertRecords: Send + Sync {
    /// Point the files alerts attach inside `source`, a repository's
    /// directory that moved, at `destination`.
    fn rebase_attachments(&self, tx: &Write<'_>, source: &Path, destination: &Path) -> Result<()>;
}
