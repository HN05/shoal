use shoal_store::{Read, State, Write};
use std::{
    collections::{BTreeMap, HashSet},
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
use shoal_daemon_base::stops::HandoverAuthority;
use shoal_ids::{cache_claim_ids::CacheClaimId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_interface_derive::interface;
use shoal_protocol::runs::Tokens;
use shoal_protocol::{
    model::{Repository, Space, SyncedRepository, Workspace},
    scope_tokens::ScopeToken,
    space_names::SpaceSelector,
    state::WorkspaceState,
};
use shoal_refs::BranchName;
use shoal_schedule::warmth::Demand;
use shoal_store::lifecycle::Reservation;
use tokio::sync::watch;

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

#[interface]
pub trait Spaces: Send + Sync {
    fn creation_cancelled(&self, id: &SpaceId) -> Result<bool>;

    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>>;

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>>;
}

#[interface]
pub trait Removals: Send + Sync {
    /// Refuses a workspace that is busy or whose worktree is not verifiably its
    /// own.
    fn ensure_removable_workspace<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<()>>;

    /// Removes the space `id`, whose agents stop within `handovers`.
    fn remove_for_repository<'a>(
        &'a self,
        id: &'a SpaceId,
        handovers: HandoverAuthority,
    ) -> BoxFuture<'a, Result<()>>;
}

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

#[interface]
pub trait OutsideChats: Send + Sync {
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

#[interface]
pub trait Imports: Send + Sync {
    fn ensure_no_import_in(&self, imports: ShoalDir) -> BoxFuture<'_, Result<()>>;
}

#[interface]
pub trait Followers: Send + Sync {
    fn repository_config_changed(&self);
}

#[interface]
pub trait Gate: Send + Sync {
    fn ensure_no_gate_runs_in<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Runner: Send + Sync {
    fn delete_runner_of_removed<'a>(&'a self, repo: &'a Repository) -> BoxFuture<'a, Result<()>>;
}

/// Jobs that run their steps in their workspace's containers, as a
/// `[shoal, docker]` job does.
#[interface]
pub trait JobWorkspaces: Send + Sync {
    fn runs_workspace_containers<'a>(
        &'a self,
        repository: &'a RepositoryId,
    ) -> BoxFuture<'a, WorkspaceContainerJobs>;

    fn job_in_workspace_containers(&self, id: &SpaceId) -> bool;
}

#[interface]
pub trait Links: Send + Sync {
    fn delete_proposal_files<'a>(&'a self, repo: &'a Repository) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait ImportedSessions: Send + Sync {
    fn remove_imported_sessions<'a>(&'a self, repo: &'a Repository) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait SpaceFiles: Send + Sync {
    fn delete_repository_fetched<'a>(&'a self, repo: &'a Repository) -> BoxFuture<'a, Result<()>>;

    fn delete_repository_files<'a>(&'a self, repo: &'a Repository) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Agents: Send + Sync {
    /// Returns whether the agents' configs were read, which the removal then
    /// forgets.
    fn trust_removed<'a>(
        &'a self,
        repo: &'a Repository,
        paths: Vec<PathBuf>,
    ) -> BoxFuture<'a, bool>;

    fn trust_moved<'a>(
        &'a self,
        repo: &'a Repository,
        moves: Vec<(PathBuf, PathBuf)>,
    ) -> BoxFuture<'a, ()>;

    fn forget_agent_environments<'a>(&'a self, repo: &'a Repository) -> BoxFuture<'a, ()>;
}

#[interface]
pub trait Branches: Send + Sync {
    /// Returns the default branch. The caller holds the repository's fetch gate.
    fn fetch_default_remotes<'a>(
        &'a self,
        repo: &'a Repository,
    ) -> BoxFuture<'a, Result<BranchName>>;

    /// The caller holds the repository's Git gate.
    fn fast_forward_default<'a>(
        &'a self,
        repo: &'a Repository,
        default: &'a BranchName,
    ) -> BoxFuture<'a, Result<SyncedRepository>>;
}

#[interface]
pub trait Host: Send + Sync {
    /// Whether memory and the disks of `paths` are clear of their overload
    /// warning thresholds, so a seed's spare adds no load to a strained
    /// host. A failed reading defers it.
    fn clear_of_overload(&self, paths: &[&Path]) -> bool;
}

#[interface]
pub trait Containers: Send + Sync {
    fn job_runtime(&self) -> BoxFuture<'_, RuntimeAnswer>;

    fn image_id<'a>(
        &'a self,
        runtime: &'a JobRuntime,
        image: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>>>;

    fn pull_image<'a>(
        &'a self,
        runtime: &'a JobRuntime,
        image: &'a str,
    ) -> BoxFuture<'a, Result<()>>;

    fn container_usage<'a>(
        &'a self,
        docker_host: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<Option<TreeUsage>>>;

    fn container_oom_killed<'a>(
        &'a self,
        docker_host: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<bool>>;

    /// Removes the container whether it runs or has gone.
    fn remove_container<'a>(
        &'a self,
        docker_host: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Queue: Send + Sync {
    /// Ask the agent queue to admit the build `request` describes, at the
    /// memory its earlier builds estimate. The admission ends when the
    /// returned value drops.
    fn admit_seed_build<'a>(
        &'a self,
        request: SeedRequest<'a>,
    ) -> BoxFuture<'a, Result<Box<dyn SeedAdmission + 'a>>>;

    /// The caches of `repository` whose warmings an earlier daemon ran and
    /// that still hold exclusive caches.
    fn left_warmings(&self, repository: &RepositoryId) -> Vec<String>;

    /// Release what the earlier warmings of `cache` hold, once their steps
    /// outside containers are gone too.
    fn end_left_warmings(&self, repository: &RepositoryId, cache: &str);

    /// The claims of exclusive caches in `repository`, whose temporary
    /// directories stay.
    fn cache_claims(&self, repository: &RepositoryId) -> HashSet<CacheClaimId>;

    fn seed_waits_changed(&self);

    /// Whether the user asked the agent that waits for the preparation of
    /// `space` to start at once, whatever the queue holds.
    fn asked_at_once(&self, space: &SpaceId) -> bool;
}

/// A build of the seed of `repository`'s `cache`.
#[derive(Debug, Clone)]
pub struct SeedRequest<'a> {
    pub repository: &'a RepositoryId,
    pub cache: &'a str,
    /// How its steps run their jobs.
    pub jobs: SeedJobs,
    /// Protection stopped its last build, so this one waits for healthy
    /// readings too.
    pub after_stop: bool,
    /// The warmings of other caches it may wait for.
    pub demands: Vec<Demand>,
    /// The exclusive caches it writes, which it claims as it is admitted.
    pub exclusive: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedJobs {
    /// As many as the jobserver's grants allow, which the queue sizes.
    Granted,
    /// As many as the build's tools choose, which no jobserver reaches, as
    /// in an image's container.
    Unbounded,
}

pub trait SeedAdmission: Send + Sync {
    fn admitted(&mut self) -> BoxFuture<'_, ()>;

    fn stopped(&self) -> watch::Receiver<bool>;

    fn using(&self, memory_bytes: u64, swapped_bytes: u64, cached_bytes: u64);

    /// The build used `cpu` since its previous read, while running `jobs`.
    /// Its curve records each read.
    fn reads(&self, memory_bytes: u64, cpu: Option<Cpu>, jobs: Option<u32>);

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

    /// What holds the build's exclusive caches once it is admitted, with
    /// which its steps are marked.
    fn cache_claim(&self) -> Option<CacheClaimId>;

    /// None where the daemon leaves the build's jobs to its tools.
    fn jobserver_grants(&self) -> Option<watch::Receiver<u32>>;

    fn jobserver_holds(&self, tokens: Tokens);
}

pub trait Records: Send + Sync {
    fn spaces(&self) -> &dyn SpaceRecords;
    fn leases(&self) -> &dyn LeaseRecords;
    fn queue(&self) -> &dyn QueueRecords;
    fn approvals(&self) -> &dyn ApprovalRecords;
    fn jobs(&self) -> &dyn JobRecords;
    fn triggers(&self) -> &dyn TriggerRecords;
    fn alerts(&self) -> &dyn AlertRecords;
}

#[interface]
pub trait SpaceRecords: Send + Sync {
    fn workspaces(&self, db: &Read<'_>) -> Result<Vec<Workspace>>;

    /// Every worktree, by name, whether a space works in it or only holds
    /// it: as the space working in it acts in it, else as a holder does.
    fn worktrees(&self, db: &Read<'_>) -> Result<Vec<Workspace>>;

    fn removal_depth(&self, state: &State, id: &SpaceId) -> u32;

    /// Whether the repository `id` still has a space, a kept branch, or an
    /// unexpired checkpoint, removal record or removed space's files.
    fn spaces_kept(&self, state: &State, id: &RepositoryId) -> bool;

    fn forget_removed_spaces(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()>;

    fn changing_branch(&self, state: &State, id: &SpaceId) -> bool;

    fn chats_in(&self, state: &State, id: &RepositoryId) -> bool;

    fn workspace_states(
        &self,
        state: &State,
        id: &RepositoryId,
    ) -> BTreeMap<SpaceId, WorkspaceState>;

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

    fn rebase_workspace_paths(
        &self,
        tx: &Write<'_>,
        id: &RepositoryId,
        source: &Path,
        destination: &Path,
    ) -> Result<()>;
}

#[interface]
pub trait LeaseRecords: Send + Sync {
    fn ensure_no_external_leases(&self, state: &State, id: &RepositoryId) -> Result<()>;

    /// Whether another repository's workspace borrows the checkout as a
    /// resource.
    fn borrowed(&self, state: &State, id: &RepositoryId) -> bool;

    /// Whether a lease handed the checkout to a caller.
    fn checkout_leased(&self, state: &State, id: &RepositoryId) -> bool;

    fn forget_repository_pools(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()>;
}

#[interface]
pub trait QueueRecords: Send + Sync {
    fn queues_in(&self, state: &State, id: &RepositoryId) -> bool;

    /// Whether an agent launch, or a CI job other than one waiting for the
    /// runner, is queued for the repository `id`.
    fn queues_work_in(&self, state: &State, id: &RepositoryId) -> bool;
}

#[interface]
pub trait ApprovalRecords: Send + Sync {
    fn requests_in(&self, state: &State, id: &RepositoryId) -> Result<bool>;

    fn rebase_proposal_files(
        &self,
        tx: &Write<'_>,
        source: &Path,
        destination: &Path,
    ) -> Result<()>;
}

#[interface]
pub trait JobRecords: Send + Sync {
    fn reruns_in(&self, state: &shoal_store::State, id: &RepositoryId) -> bool;

    /// Whether a CI job the runner claimed runs in the space `id`.
    fn claimed(&self, state: &State, id: &SpaceId) -> bool;
}

#[interface]
pub trait TriggerRecords: Send + Sync {
    fn forget_repository_triggers(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()>;
}

#[interface]
pub trait AlertRecords: Send + Sync {
    fn rebase_attachments(&self, tx: &Write<'_>, source: &Path, destination: &Path) -> Result<()>;
}
