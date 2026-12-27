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
        reruns::{CutOffJob, RerunJob},
    },
    launches::{Launch, LaunchSource},
    model::{QueueEntry, QueuedJob, Repository, Space, Workspace, WorkspaceUsage},
    protocol::ItemContext,
    space_names::{SpaceName, SpaceSelector},
    time::UnixTime,
};
use shoal_refs::CommitId;

pub trait Daemon: Send + Sync {
    fn repositories(&self) -> &dyn Repositories;
    fn settings(&self) -> &dyn Settings;
    fn queue(&self) -> &dyn Queue;
    fn agents(&self) -> &dyn Agents;
    fn messages(&self) -> &dyn Messages;
    fn launches(self: Arc<Self>) -> Arc<dyn Launches>;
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
    fn links(&self) -> &dyn Links;
    fn coordinators(&self) -> &dyn Coordinators;
}

#[interface]
pub trait Repositories: Send + Sync {
    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>>;

    fn repository<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Repository>>;

    fn named_repository<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Repository>>;

    fn context_repository(
        &self,
        context: Option<ItemContext>,
    ) -> BoxFuture<'_, Result<Option<RepositoryId>>>;

    fn ensure_repository_available<'a>(&'a self, id: &'a RepositoryId)
    -> BoxFuture<'a, Result<()>>;
}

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

    fn acts_on_global_config(&self) -> bool;
}

#[interface]
pub trait Queue: Send + Sync {
    fn queue_entries(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>>;

    /// Those of CI jobs, without their rank, position, wait and estimate.
    fn job_entries(&self) -> Result<Vec<QueueEntry>>;

    fn live_queue_entries(&self) -> BoxFuture<'_, Result<HashSet<QueueEntryId>>>;

    fn started_launch<'a>(
        &'a self,
        entry: &'a QueueEntryId,
    ) -> BoxFuture<'a, Result<Option<SpaceId>>>;

    fn queued_issues(&self) -> BoxFuture<'_, Result<HashSet<ItemRef>>>;

    fn job_could_start(&self) -> BoxFuture<'_, Result<bool>>;

    fn wake_admission(&self);

    fn queue_suspended(&self) -> bool;

    /// A suspension waits until the claim drops.
    fn claim_admission(&self) -> BoxFuture<'_, Result<Claim>>;

    fn job_tokens(&self, space: &SpaceId) -> Option<Tokens>;

    /// None once taken, or where a restart lost it.
    fn take_admitted_job(&self, entry: &QueueEntryId) -> Option<AdmittedJob>;
}

#[interface]
pub trait Agents: Send + Sync {
    fn agent_spaces(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>>;
}

#[interface]
pub trait Messages: Send + Sync {
    /// Wakes an idle or asleep agent, and waits for a stopped one to run, as
    /// `shoal send --wake` does.
    fn send_message<'a>(&'a self, id: &'a SpaceId, message: String) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Launches: Send + Sync {
    fn launch(
        self: Arc<Self>,
        launch: Launch,
        source: LaunchSource,
    ) -> BoxFuture<'static, Result<SpaceId>>;

    fn firing_launch<'a>(&'a self, firing: &'a FiringId) -> BoxFuture<'a, Result<Option<SpaceId>>>;
}

#[interface]
pub trait ReviewRequests: Send + Sync {
    /// Requests the review of the reviewer `launch`'s PR already has, at its
    /// current head, else of a new one. Where no agent of the reviewer runs,
    /// its agent starts with what `launch` gives it but its task. The review
    /// publishes itself.
    fn request_review(self: Arc<Self>, launch: Launch) -> BoxFuture<'static, Result<SpaceId>>;
}

#[interface]
pub trait Permissions: Send + Sync {
    /// An error refuses the action, or makes it an approval request.
    fn authorize<'a>(
        &'a self,
        caller: &'a Caller,
        key: PermissionKey,
        action: String,
        repository: Option<RepositoryId>,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Spaces: Send + Sync {
    fn present_spaces(&self) -> BoxFuture<'_, Result<Vec<Space>>>;

    fn workspace_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Workspace>>;

    /// Finds task spaces too.
    fn space_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>>;

    fn select_space_id<'a>(&'a self, selector: &'a SpaceSelector)
    -> BoxFuture<'a, Result<SpaceId>>;
}

#[interface]
pub trait Assignments: Send + Sync {
    fn owned_issues(&self) -> BoxFuture<'_, Result<HashSet<ItemRef>>>;
}

#[interface]
pub trait Blockers: Send + Sync {
    fn blocking_issues(&self) -> BoxFuture<'_, Result<HashMap<ItemRef, Vec<SpaceId>>>>;
}

#[interface]
pub trait Usage: Send + Sync {
    fn workspace_usage(&self, id: &SpaceId) -> Option<WorkspaceUsage>;

    fn workspace_containers(&self, id: &SpaceId) -> Option<ContainerUsage>;

    fn workspace_sample(&self, id: &SpaceId) -> Option<WorkspaceSample>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkspaceSample {
    pub usage: WorkspaceUsage,
    pub programs: Programs,
    pub sampled_at: UnixTime,
}

#[interface]
pub trait Executions: Send + Sync {
    fn job_execution_runs<'a>(
        &'a self,
        place: &'a JobPlace,
        id: &'a ExecutionId,
    ) -> BoxFuture<'a, Result<bool>>;

    fn space_execution<'a>(&'a self, id: &'a SpaceId)
    -> BoxFuture<'a, Result<Option<ExecutionId>>>;

    fn execution_recorded<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Result<bool>>;

    fn space_has_executions<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    /// The execution outlives the daemon and the service it runs as.
    fn launch_job_command<'a>(
        &'a self,
        place: &'a JobPlace,
        wrapper: JobWrapper,
        command: JobCommand,
    ) -> BoxFuture<'a, Result<ExecutionId>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobWrapper {
    pub log: PathBuf,
    pub jobserver: Option<PathBuf>,
    pub engine: Option<JobEngine>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobEngine {
    pub socket: PathBuf,
    pub upstream: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobPlace {
    pub space: SpaceId,
    pub directory: PathBuf,
}

#[interface]
pub trait Stops: Send + Sync {
    /// Spares the runner, and stops leftovers whose parent is gone.
    fn stop_job_processes<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Vec<StoppedProcess>>>;

    /// Stops the processes as [`Self::stop_job_processes`] does, after `first`,
    /// which signals nothing should it fail. In a workspace, it reserves the
    /// lifecycle for both, so another lifecycle operation refuses them.
    fn interrupt_job_processes<'a>(
        &'a self,
        id: &'a SpaceId,
        first: BoxFuture<'a, Result<()>>,
    ) -> BoxFuture<'a, Result<Vec<StoppedProcess>>>;

    /// Saves nothing.
    fn stop_job_runner<'a>(&'a self, id: &'a SpaceId, cause: EndCause)
    -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Workspaces: Send + Sync {
    fn move_job_workspace<'a>(
        &'a self,
        id: &'a SpaceId,
        commit: &'a CommitId,
        reference: Option<&'a str>,
    ) -> BoxFuture<'a, Result<()>>;

    fn workspace_environment<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<BTreeMap<String, String>>>;

    fn workspace_directories<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<PathBuf>>>;

    /// The space's claim goes with it.
    fn remove_claimed_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    /// Gives the space back to the job as the task space it waits in. Its claim
    /// goes, and its queue entry stays.
    fn return_job_workspace<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    /// `claim` commits with the workspace, which holds the repository's Git
    /// gate until it is checked out.
    fn record_job_workspace<'a>(
        &'a self,
        space: &'a SpaceId,
        repository: &'a RepositoryId,
        directory: &'a str,
        at: (&'a CommitId, Option<&'a str>),
        claim: RecordClaim,
    ) -> BoxFuture<'a, Result<Box<dyn RecordedJobWorkspace<'a> + 'a>>>;
}

pub type RecordClaim = Box<dyn FnOnce(&Write<'_>) -> Result<()> + Send>;

/// Holds its repository's Git gate until it is checked out or it drops.
pub trait RecordedJobWorkspace<'a>: Send {
    fn id(&self) -> &SpaceId;

    fn check_out(self: Box<Self>) -> BoxFuture<'a, Result<Workspace>>;
}

#[interface]
pub trait Leases: Send + Sync {
    /// A pool that needs approval fails, since a job cannot ask for it.
    fn hold_permit<'a>(
        &'a self,
        id: &'a SpaceId,
        pool: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<bool>>;
}

#[interface]
pub trait JobContainers: Send + Sync {
    fn job_runtime(&self) -> BoxFuture<'_, Option<JobRuntime>>;

    fn job_runtime_answer(&self) -> BoxFuture<'_, RuntimeAnswer>;

    fn job_container_removal<'a>(
        &'a self,
        docker_host: &'a str,
        space: &'a SpaceId,
    ) -> BoxFuture<'a, Result<JobContainerRemoval>>;

    fn job_image<'a>(
        &'a self,
        docker_host: &'a str,
        space: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<String>>>;

    /// A runtime that cannot list them is left out.
    fn job_container_spaces(&self) -> BoxFuture<'_, Vec<(String, SpaceId)>>;

    fn remove_job_containers<'a>(
        &'a self,
        docker_host: &'a str,
        removal: &'a JobContainerRemoval,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Links: Send + Sync {
    /// Queue `message`, that a job runs again, among the activity of the space
    /// `id`, under the run, PR or branch it follows the job by.
    fn queue_rerun<'a>(
        &'a self,
        id: &'a SpaceId,
        followed: String,
        message: String,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Hub: Send + Sync {
    /// Returns whether the hub keeps them now: false on the hub's own machine
    /// and on one in no hub.
    fn hand_cut_off_jobs(&self, jobs: Vec<CutOffJob>) -> BoxFuture<'_, Result<bool>>;

    /// The rerun's estimate starts from `bound` on every machine. On a machine
    /// in no hub, this does nothing.
    fn tell_job_stopped(&self, bound: JobLowerBound) -> BoxFuture<'_, Result<()>>;

    /// Have the other machines tell their spaces that `job` runs again. On a
    /// machine in no hub, this does nothing.
    fn tell_rerun<'a>(&'a self, job: &'a RerunJob) -> BoxFuture<'a, Result<()>>;

    /// Returns the spaces of the jobs this machine queued itself that it drops,
    /// as another machine claims each. None in no hub. Fails while the hub
    /// cannot be asked.
    fn report_jobs(
        &self,
        report: JobReport,
        heard: Option<HeardRevision>,
    ) -> BoxFuture<'_, Result<Option<Vec<SpaceId>>>>;

    /// A poll reads it before it lists the forge's jobs.
    fn pool_revision_heard(&self) -> Option<HeardRevision>;
}

#[derive(Debug, Clone, Default)]
pub struct RecordedExecutions {
    pub ids: HashSet<ExecutionId>,
    pub spaces: HashSet<SpaceId>,
}

pub struct WaitingEntry {
    pub id: QueueEntryId,
    pub name: SpaceName,
    pub job: QueuedJob,
    pub space: Option<SpaceId>,
}

/// The record interfaces run on the store's thread, so their methods return no
/// futures.
pub trait Records: Send + Sync {
    fn queue(&self) -> &dyn QueueRecords;
    fn executions(&self) -> &dyn ExecutionRecords;
    fn spaces(&self) -> &dyn SpaceRecords;
}

#[interface]
pub trait SpaceRecords: Send + Sync {
    fn record_job_space(
        &self,
        db: &Write<'_>,
        repository: &RepositoryId,
        name: &SpaceName,
    ) -> Result<SpaceId>;

    fn record_pooled_job_space(
        &self,
        db: &Write<'_>,
        repository: &RepositoryId,
        space: (&SpaceId, &SpaceName, SpaceNumber),
    ) -> Result<()>;

    /// A space that is gone, or that a claim took for the job's workspace,
    /// stays.
    fn remove_job_space(&self, db: &Write<'_>, id: &SpaceId) -> Result<()>;

    fn show_job_space(&self, db: &Write<'_>, id: &SpaceId) -> Result<()>;

    /// Also releases the permit the claim took in that space.
    fn hide_job_space(&self, db: &Write<'_>, id: &SpaceId) -> Result<()>;
}

#[derive(Debug, Default)]
pub struct UnlistedJobs {
    pub kept: HashSet<String>,
    pub forgotten: Vec<SpaceId>,
}

#[interface]
pub trait QueueRecords: Send + Sync {
    fn forget_job_entries(&self, db: &Write<'_>, repository: &RepositoryId)
    -> Result<Vec<SpaceId>>;

    fn waiting_jobs(&self, state: &State) -> Vec<(QueueEntryId, RepositoryId, QueuedJob)>;

    fn waiting_job_entries(&self, state: &State, repository: &RepositoryId) -> Vec<WaitingEntry>;

    fn admitted_jobs(&self, state: &State) -> Vec<(QueueEntryId, RepositoryId, QueuedJob)>;

    fn admitted_job_entries(&self, state: &State, repository: &RepositoryId) -> Vec<WaitingEntry>;

    fn remove_queue_entry(&self, db: &Write<'_>, id: &QueueEntryId) -> Result<()>;

    fn return_job_entry(&self, db: &Write<'_>, id: &QueueEntryId) -> Result<()>;

    fn delete_waiting_entry(&self, db: &Write<'_>, id: &QueueEntryId) -> Result<bool>;

    fn forget_unlisted_job_entries(
        &self,
        db: &Write<'_>,
        repository: &RepositoryId,
        listed: &HashSet<String>,
    ) -> Result<UnlistedJobs>;

    fn queue_job(
        &self,
        db: &Write<'_>,
        repository: &RepositoryId,
        arrived: (&QueuedJob, UnixTime),
        space: &SpaceId,
    ) -> Result<()>;

    fn job_space(&self, state: &State, id: &QueueEntryId) -> Option<SpaceId>;

    fn job_entry_of_space(
        &self,
        state: &State,
        space: &SpaceId,
    ) -> Option<shoal_daemon_base::jobs::SpaceJob>;
}

#[interface]
pub trait ExecutionRecords: Send + Sync {
    fn recorded_executions(&self, state: &State) -> RecordedExecutions;
}
