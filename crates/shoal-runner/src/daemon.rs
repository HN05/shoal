//! What the triggers and the runner need of the rest of the daemon, one
//! interface per capability of the subsystem that provides it.
use shoal_protocol::{agent_ends::EndCause, runs::Tokens};
use shoal_store::{State, Write};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::config::{Config, Effective, repo::ConfigLayers};
use shoal_curves::Programs;
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::claims::Claim;
use shoal_daemon_base::containers::{
    ContainerUsage, JobContainerRemoval, JobRuntime, RuntimeAnswer,
};
use shoal_daemon_base::jobs::AdmittedJob;
use shoal_daemon_base::notifications::Coordinators;
use shoal_forge::ci::runner::JobCommand;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::{
    execution_ids::ExecutionId,
    firing_ids::FiringId,
    queue_entry_ids::QueueEntryId,
    repository_ids::RepositoryId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_interface_derive::interface;
use shoal_protocol::{
    config::permissions::PermissionKey,
    events::StoppedProcess,
    hub::{
        pool::{HeardRevision, JobLowerBound, JobReport},
        reruns::CutOffJob,
    },
    launches::{Launch, LaunchSource},
    model::{QueueEntry, QueuedJob, Repository, Space, Workspace, WorkspaceUsage},
    protocol::ItemContext,
    space_names::{SpaceName, SpaceSelector},
    time::UnixTime,
};
use shoal_refs::CommitId;

/// The rest of the daemon, which each operation that reaches beyond the
/// triggers and the runner takes, as one interface per capability.
pub trait Daemon: Send + Sync {
    fn repositories(&self) -> &dyn Repositories;
    fn settings(&self) -> &dyn Settings;
    fn queue(&self) -> &dyn Queue;
    fn agents(&self) -> &dyn Agents;
    fn messages(&self) -> &dyn Messages;
    /// The launches, which take the daemon they run in along.
    fn launches(self: Arc<Self>) -> Arc<dyn Launches>;
    /// The review requests, which take the daemon they run in along.
    fn review_requests(self: Arc<Self>) -> Arc<dyn ReviewRequests>;
    fn permissions(&self) -> &dyn Permissions;
    fn spaces(&self) -> &dyn Spaces;
    fn assignments(&self) -> &dyn Assignments;
    fn blockers(&self) -> &dyn Blockers;
    fn usage(&self) -> &dyn Usage;
    fn executions(&self) -> &dyn Executions;
    fn stops(&self) -> &dyn Stops;
    fn workspaces(&self) -> &dyn Workspaces;
    fn leases(&self) -> &dyn Leases;
    fn job_containers(&self) -> &dyn JobContainers;
    fn hub(&self) -> &dyn Hub;
    fn coordinators(&self) -> &dyn Coordinators;
}

/// The registered repositories.
#[interface]
pub trait Repositories: Send + Sync {
    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>>;

    fn repository<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Repository>>;

    /// The registered repository `name` names, as `shoal start` reads a
    /// launch's repository.
    fn named_repository<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Repository>>;

    /// The repository a request made in `context` acts in: none without a
    /// context, or for a chat without a repository.
    fn context_repository(
        &self,
        context: Option<ItemContext>,
    ) -> BoxFuture<'_, Result<Option<RepositoryId>>>;

    /// Refuse the registered repository `id` while it is being removed.
    fn ensure_repository_available<'a>(&'a self, id: &'a RepositoryId)
    -> BoxFuture<'a, Result<()>>;
}

/// The settings of repositories and workspaces, after their config layers.
#[interface]
pub trait Settings: Send + Sync {
    fn repository_layers<'a>(&'a self, id: &'a RepositoryId)
    -> BoxFuture<'a, Result<ConfigLayers>>;

    fn repository_settings_from<'a>(
        &'a self,
        config: &'a Config,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Effective>>;

    fn workspace_settings<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>>;

    /// Whether this daemon acts on what the global config sets up for the
    /// machine, such as its global triggers and its webhook listener.
    fn acts_on_global_config(&self) -> bool;
}

/// The agent queue, which admits agents and CI jobs.
#[interface]
pub trait Queue: Send + Sync {
    fn queue_entries(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>>;

    /// The agent queue's entries that wait or start, not those that failed.
    fn live_queue_entries(&self) -> BoxFuture<'_, Result<HashSet<QueueEntryId>>>;

    /// The space the queued launch `entry` opened, once it did.
    fn started_launch<'a>(
        &'a self,
        entry: &'a QueueEntryId,
    ) -> BoxFuture<'a, Result<Option<SpaceId>>>;

    /// The issues of local launches without a recorded space.
    fn queued_issues(&self) -> BoxFuture<'_, Result<HashSet<ItemRef>>>;

    /// Whether some CI job could start now beside the agents and jobs in
    /// use.
    fn job_could_start(&self) -> BoxFuture<'_, Result<bool>>;

    /// Have admission look at the agent queue again, as once a claim ends.
    fn wake_admission(&self);

    /// Whether the agent queue holds admission, as while the system shuts
    /// down or the machine sleeps.
    fn queue_suspended(&self) -> bool;

    /// Claim the agent queue's gate until the claim drops, so a suspension
    /// waits for what admission records meanwhile.
    fn claim_admission(&self) -> BoxFuture<'_, Result<Claim>>;

    /// The jobs the CI job in the workspace `space` runs under its
    /// jobserver, as its wrapper last reported them.
    fn job_tokens(&self, space: &SpaceId) -> Option<Tokens>;

    /// What admission let the CI job of `entry` start with, which its
    /// claim keeps; none once taken, or where a restart lost it.
    fn take_admitted_job(&self, entry: &QueueEntryId) -> Option<AdmittedJob>;
}

/// The agents the daemon tracks.
#[interface]
pub trait Agents: Send + Sync {
    /// The spaces whose agent runs or waits in the agent queue.
    fn agent_spaces(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>>;
}

/// The messages spaces' agents receive.
#[interface]
pub trait Messages: Send + Sync {
    /// Send `message` from the user to the agent of the space `id`, as
    /// `shoal send --space` does: it wakes an idle or asleep agent, and
    /// waits for a stopped one to run.
    fn send_message<'a>(&'a self, id: &'a SpaceId, message: String) -> BoxFuture<'a, Result<()>>;
}

/// The launches of agents, as `shoal start` makes them.
#[interface]
pub trait Launches: Send + Sync {
    /// Launch `launch` as the user, through the operation `shoal start`
    /// uses, from `source`: the space it opens.
    fn launch(
        self: Arc<Self>,
        launch: Launch,
        source: LaunchSource,
    ) -> BoxFuture<'static, Result<SpaceId>>;

    /// The space whose agent the launch from `firing` starts, as this
    /// machine or the hub's pool keeps the launch; none where neither does.
    fn firing_launch<'a>(&'a self, firing: &'a FiringId) -> BoxFuture<'a, Result<Option<SpaceId>>>;
}

/// The review requests of local reviewers.
#[interface]
pub trait ReviewRequests: Send + Sync {
    /// Request a review of what `launch`, a trigger's start of a new
    /// reviewer, names, as the user's `shoal review request` does: of the
    /// reviewer it already has, at its current head, else of a new one.
    /// Where no agent of the reviewer runs, its agent starts with what
    /// `launch` gives it but its task. The review publishes itself, as a
    /// trigger's does. The reviewer's space.
    fn request_review(self: Arc<Self>, launch: Launch) -> BoxFuture<'static, Result<SpaceId>>;
}

/// The permissions that decide what callers may do.
#[interface]
pub trait Permissions: Send + Sync {
    /// Let `caller` take `action`, which `key` governs, in `repository`:
    /// an error refuses it, or makes it an approval request.
    fn authorize<'a>(
        &'a self,
        caller: &'a Caller,
        key: PermissionKey,
        action: String,
        repository: Option<RepositoryId>,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The spaces of this machine.
#[interface]
pub trait Spaces: Send + Sync {
    /// The spaces this machine has.
    fn present_spaces(&self) -> BoxFuture<'_, Result<Vec<Space>>>;

    fn workspace_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Workspace>>;

    /// The space `id`, a task's included.
    fn space_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>>;

    fn select_space_id<'a>(&'a self, selector: &'a SpaceSelector)
    -> BoxFuture<'a, Result<SpaceId>>;
}

/// The issues spaces own.
#[interface]
pub trait Assignments: Send + Sync {
    /// The issues unfinished spaces implement or plan.
    fn owned_issues(&self) -> BoxFuture<'_, Result<HashSet<ItemRef>>>;
}

/// What blocks spaces.
#[interface]
pub trait Blockers: Send + Sync {
    /// The issues the blockers of spaces name, each with those spaces.
    fn blocking_issues(&self) -> BoxFuture<'_, Result<HashMap<ItemRef, Vec<SpaceId>>>>;
}

/// What workspaces use, as the daemon samples it.
#[interface]
pub trait Usage: Send + Sync {
    /// What the workspace `id` used at its latest usage sample.
    fn workspace_usage(&self, id: &SpaceId) -> Option<WorkspaceUsage>;

    /// What of that its containers held.
    fn workspace_containers(&self, id: &SpaceId) -> Option<ContainerUsage>;

    /// What the latest usage sample found of the workspace `id`, with the
    /// programs its processes ran.
    fn workspace_sample(&self, id: &SpaceId) -> Option<WorkspaceSample>;
}

/// What a usage sample found of a workspace.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkspaceSample {
    pub usage: WorkspaceUsage,
    /// The programs its processes ran.
    pub programs: Programs,
    /// When it was read.
    pub sampled_at: UnixTime,
}

/// The executions that run jobs.
#[interface]
pub trait Executions: Send + Sync {
    /// Whether the execution `id` of a job's runner at `place` may still
    /// run, which the daemon proves from its processes.
    fn job_execution_runs<'a>(
        &'a self,
        place: &'a JobPlace,
        id: &'a ExecutionId,
    ) -> BoxFuture<'a, Result<bool>>;

    /// An execution recorded in the space `id`, if any.
    fn space_execution<'a>(&'a self, id: &'a SpaceId)
    -> BoxFuture<'a, Result<Option<ExecutionId>>>;

    /// Whether the daemon still records the execution `id`, running or
    /// awaiting reattachment.
    fn execution_recorded<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Result<bool>>;

    /// Whether the space `id` has any recorded execution, in any state.
    fn space_has_executions<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    /// Run `command` at `place` as a tracked execution that outlives the
    /// daemon, and the service it runs as, under the wrapper `wrapper`
    /// describes, returning the execution's ID.
    fn launch_job_command<'a>(
        &'a self,
        place: &'a JobPlace,
        wrapper: JobWrapper,
        command: JobCommand,
    ) -> BoxFuture<'a, Result<ExecutionId>>;
}

/// What the wrapper of a job's runner holds for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobWrapper {
    /// The log the runner's output goes to.
    pub log: PathBuf,
    /// The fifo of the jobserver the job runs under, if any.
    pub jobserver: Option<PathBuf>,
    /// The container runtime's API it serves the runner of a job that runs
    /// in containers.
    pub engine: Option<JobEngine>,
}

/// The socket a job's wrapper serves its runner the container runtime's API
/// on, and the runtime's own socket it forwards each request to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobEngine {
    pub socket: PathBuf,
    pub upstream: PathBuf,
}

/// Where a claimed job's runner runs: the space the job runs in, a
/// workspace or its task space, and the directory its runner runs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobPlace {
    pub space: SpaceId,
    pub directory: PathBuf,
}

/// The stops of jobs' executions and of their processes.
#[interface]
pub trait Stops: Send + Sync {
    /// Stop every process of the space `id` a job runs in but its runner,
    /// leftovers whose parent is gone included, returning what it stopped.
    fn stop_job_processes<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Vec<StoppedProcess>>>;

    /// Stop every process of the space `id` a job runs in but its runner,
    /// as [`Self::stop_job_processes`] does, after `first`, which signals
    /// nothing should it fail. In a workspace, it reserves the lifecycle
    /// for both, so another lifecycle operation refuses them.
    fn interrupt_job_processes<'a>(
        &'a self,
        id: &'a SpaceId,
        first: BoxFuture<'a, Result<()>>,
    ) -> BoxFuture<'a, Result<Vec<StoppedProcess>>>;

    /// Stop the runner of the job in the space `id` for `cause`, saving
    /// nothing.
    fn stop_job_runner<'a>(&'a self, id: &'a SpaceId, cause: EndCause)
    -> BoxFuture<'a, Result<()>>;
}

/// The spaces jobs run in: workspaces, and task spaces for jobs without a
/// worktree.
#[interface]
pub trait Workspaces: Send + Sync {
    /// Move the job workspace `id` to `commit`, fetched by `reference` when
    /// it is not there yet.
    fn move_job_workspace<'a>(
        &'a self,
        id: &'a SpaceId,
        commit: &'a CommitId,
        reference: Option<&'a str>,
    ) -> BoxFuture<'a, Result<()>>;

    /// The variables the processes of the workspace `id` get, as an
    /// external caller's do: its `[env]`, its `TMPDIR` and its worktree's.
    fn workspace_environment<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<BTreeMap<String, String>>>;

    /// The directories of the host the processes of the workspace `id` use:
    /// its worktree, its repository's Git directory, its caches and its
    /// temporary directory.
    fn workspace_directories<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<PathBuf>>>;

    /// Remove the space `id` a claimed job runs in, a workspace or its task
    /// space, whatever it holds; its claim goes with it.
    fn remove_claimed_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    /// Remove the worktree of the job workspace `id`, whose claim gave way
    /// before the job started, and give the space back to the job as the
    /// task space it waits in; its claim goes, and its entry stays.
    fn return_job_workspace<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    /// Record a workspace of `repository` at `commit` in the job's space
    /// `space`, before it is checked out. `directory` names its directory,
    /// and `reference` fetches the commit when it is missing. The workspace
    /// holds the repository's Git gate until it is checked out.
    fn record_job_workspace<'a>(
        &'a self,
        space: &'a SpaceId,
        repository: &'a RepositoryId,
        directory: &'a str,
        at: (&'a CommitId, Option<&'a str>),
    ) -> BoxFuture<'a, Result<Box<dyn RecordedJobWorkspace<'a> + 'a>>>;
}

/// A job workspace recorded and not yet checked out, which holds its
/// repository's Git gate until it is or it drops.
pub trait RecordedJobWorkspace<'a>: Send {
    fn id(&self) -> &SpaceId;

    fn check_out(self: Box<Self>) -> BoxFuture<'a, Result<Workspace>>;
}

/// The leases of resource pools, which jobs hold.
#[interface]
pub trait Leases: Send + Sync {
    /// Take one lease named `name` from `pool` for the job workspace `id`,
    /// returning whether the pool had one; a pool that needs approval
    /// fails, since a job cannot ask for it.
    fn hold_permit<'a>(
        &'a self,
        id: &'a SpaceId,
        pool: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<bool>>;
}

/// The container runtimes that run the containers of CI jobs, each by the
/// `DOCKER_HOST` that names its API.
#[interface]
pub trait JobContainers: Send + Sync {
    /// The runtime that runs new jobs' containers, none where no runtime
    /// serves its API on this machine.
    fn job_runtime(&self) -> BoxFuture<'_, Option<JobRuntime>>;

    /// The same runtime, or whether a runtime's API did not answer in time.
    fn job_runtime_answer(&self) -> BoxFuture<'_, RuntimeAnswer>;

    /// What removing the containers of the CI job in `space` on the API at
    /// `docker_host` deletes, as it lists them now.
    fn job_container_removal<'a>(
        &'a self,
        docker_host: &'a str,
        space: &'a SpaceId,
    ) -> BoxFuture<'a, Result<JobContainerRemoval>>;

    /// The image the CI job in `space` on the API at `docker_host` runs its
    /// steps in, as the job named it, once its container exists.
    fn job_image<'a>(
        &'a self,
        docker_host: &'a str,
        space: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<String>>>;

    /// The spaces of the CI jobs whose containers a runtime lists, with the
    /// `DOCKER_HOST` of its API; a runtime that cannot list them is left
    /// out.
    fn job_container_spaces(&self) -> BoxFuture<'_, Vec<(String, SpaceId)>>;

    /// Delete what `removal` names on the API at `docker_host`.
    fn remove_job_containers<'a>(
        &'a self,
        docker_host: &'a str,
        removal: &'a JobContainerRemoval,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The hub, which pools and reruns the CI jobs of its machines.
#[interface]
pub trait Hub: Send + Sync {
    /// Hand the hub `jobs`, which this machine cut off, to rerun in its
    /// place, returning whether it keeps them now: false on the hub's own
    /// machine and on one in no hub.
    fn hand_cut_off_jobs(&self, jobs: Vec<CutOffJob>) -> BoxFuture<'_, Result<bool>>;

    /// Tell the hub's pool what a CI job needs at least, as protection
    /// stopping a run of it showed, which its rerun's estimate starts from
    /// on every machine. Nothing on a machine in no hub.
    fn tell_job_stopped(&self, bound: JobLowerBound) -> BoxFuture<'_, Result<()>>;

    /// Report `report`, one poll of a repository's waiting jobs, which
    /// began once this machine had `heard` of the pool's revision, to the
    /// hub's pool. Returns the spaces of the jobs this machine queued itself
    /// that it drops, as another machine claims each; the rest stay its
    /// claims. None in no hub. It fails while the hub cannot be asked.
    fn report_jobs(
        &self,
        report: JobReport,
        heard: Option<HeardRevision>,
    ) -> BoxFuture<'_, Result<Option<Vec<SpaceId>>>>;

    /// The pool's latest revision this machine heard in a reply to its job
    /// reports, none before the first. A poll reads it before it lists the
    /// forge's jobs.
    fn pool_revision_heard(&self) -> Option<HeardRevision>;
}

/// The executions the daemon records: their IDs and the spaces they run in.
#[derive(Debug, Clone, Default)]
pub struct RecordedExecutions {
    pub ids: HashSet<ExecutionId>,
    pub spaces: HashSet<SpaceId>,
}

pub struct WaitingEntry {
    pub id: QueueEntryId,
    pub name: SpaceName,
    pub job: QueuedJob,
    /// The space recorded for the job, which its entry names.
    pub space: Option<SpaceId>,
}

/// The records of other subsystems the runner reads and writes in its own
/// transactions, one interface per subsystem. Their methods run on the
/// store's thread, so they return no futures.
pub trait Records: Send + Sync {
    fn queue(&self) -> &dyn QueueRecords;
    fn executions(&self) -> &dyn ExecutionRecords;
    fn spaces(&self) -> &dyn SpaceRecords;
}

/// The spaces of the CI jobs that wait in the queue, which the jobs keep
/// from queue time until they leave unclaimed or end.
#[interface]
pub trait SpaceRecords: Send + Sync {
    /// Record a space named `name` for a waiting job of `repository`,
    /// numbered as any space is, for its entry to name.
    fn record_job_space(
        &self,
        db: &Write<'_>,
        repository: &RepositoryId,
        name: &SpaceName,
    ) -> Result<SpaceId>;

    /// Record the space `id`, numbered `number`, for a job of `repository`
    /// this machine claimed from the hub's pool, which kept them.
    fn record_pooled_job_space(
        &self,
        db: &Write<'_>,
        repository: &RepositoryId,
        space: (&SpaceId, &SpaceName, SpaceNumber),
    ) -> Result<()>;

    /// Remove the space `id` of a job that left the queue unclaimed, which
    /// frees its number. One that is gone, or that a claim took for the
    /// job's workspace, stays as it is.
    fn remove_job_space(&self, db: &Write<'_>, id: &SpaceId) -> Result<()>;

    /// Show the task space `id` of a job its claim runs there without a
    /// worktree, as lists show a job's workspace.
    fn show_job_space(&self, db: &Write<'_>, id: &SpaceId) -> Result<()>;

    /// Hide the task space `id` of a job whose claim gave way before the
    /// job started, where the job waits again, and release the permit the
    /// claim took there.
    fn hide_job_space(&self, db: &Write<'_>, id: &SpaceId) -> Result<()>;
}

/// The job entries a poll keeps and the spaces of those it forgot.
#[derive(Debug, Default)]
pub struct UnlistedJobs {
    /// The handles of the jobs it keeps: listed, or admitted.
    pub kept: HashSet<String>,
    pub forgotten: Vec<SpaceId>,
}

/// The agent queue's rows the runner changes.
#[interface]
pub trait QueueRecords: Send + Sync {
    /// Delete every job entry of `repository`, returning the spaces they
    /// named.
    fn forget_job_entries(&self, db: &Write<'_>, repository: &RepositoryId)
    -> Result<Vec<SpaceId>>;

    fn waiting_jobs(&self, state: &State) -> Vec<(QueueEntryId, RepositoryId, QueuedJob)>;

    fn waiting_job_entries(&self, state: &State, repository: &RepositoryId) -> Vec<WaitingEntry>;

    fn admitted_jobs(&self, state: &State) -> Vec<(QueueEntryId, RepositoryId, QueuedJob)>;

    /// `repository`'s job entries admission let start, as
    /// [`Self::waiting_job_entries`] reads the waiting ones.
    fn admitted_job_entries(&self, state: &State, repository: &RepositoryId) -> Vec<WaitingEntry>;

    fn remove_queue_entry(&self, db: &Write<'_>, id: &QueueEntryId) -> Result<()>;

    /// Put the admitted entry `id` back in the queue, where it waits again.
    fn return_job_entry(&self, db: &Write<'_>, id: &QueueEntryId) -> Result<()>;

    /// Delete the entry `id` if it still waits, returning whether it did.
    fn delete_waiting_entry(&self, db: &Write<'_>, id: &QueueEntryId) -> Result<bool>;

    /// Delete `repository`'s waiting job entries whose handles are not
    /// among `listed`.
    fn forget_unlisted_job_entries(
        &self,
        db: &Write<'_>,
        repository: &RepositoryId,
        listed: &HashSet<String>,
    ) -> Result<UnlistedJobs>;

    /// Queue `job` of `repository` behind the work already waiting, in
    /// the space `space` recorded for it; its rank decides when it starts.
    fn queue_job(
        &self,
        db: &Write<'_>,
        repository: &RepositoryId,
        job: &QueuedJob,
        space: &SpaceId,
    ) -> Result<()>;

    /// The space the job entry `id` names, while it is queued or admitted.
    fn job_space(&self, state: &State, id: &QueueEntryId) -> Option<SpaceId>;

    /// The job entry that names the space `space`, if one does.
    fn job_entry_of_space(
        &self,
        state: &State,
        space: &SpaceId,
    ) -> Option<shoal_daemon_base::jobs::SpaceJob>;
}

/// The executions' records.
#[interface]
pub trait ExecutionRecords: Send + Sync {
    /// The executions the daemon records, running or awaiting
    /// reattachment.
    fn recorded_executions(&self, state: &State) -> RecordedExecutions;
}
