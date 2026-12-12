//! What the hub needs of the rest of the daemon, one interface per
//! capability of the subsystem that provides it.
use shoal_daemon_base::callers::reach::Question;
use shoal_store::{Read, State, Write, tree::OwnAgents};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::{
    alerts::NewAlert, callers::Caller, notifications::Coordinators, open_items::Following,
};
use shoal_ids::device_ids::DeviceId;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_interface_derive::interface;
use shoal_protocol::{
    alerts::AlertKind,
    approvals::ApprovalRequest,
    config::permissions::Permissions,
    devices::{Keeping, Kept},
    files::{Attacher, SentFile},
    forge::items::reference::ItemRef,
    hub::{
        directory::{KeptRemoved, UnfinishedBranch},
        numbering::RepositoryNumbering,
        packages::Departure,
        pool::{CarriedLogin, PooledTask},
        reruns::{CutOffJob, CutOffRerun},
        routing::ChainedMode,
    },
    model::{QueueEntry, QueuedJob, RemovedSpace, Repository, RunningAgent, Space},
    placement::snapshot::{Capacity, Demand},
    priority::Priority,
    protocol::{AppMethod, Request},
    saved::SavedSummary,
    space_names::{SpaceName, SpaceSelector},
    threads::Thread,
};

use crate::streams::{Incoming, Outgoing};

/// Everything the hub needs of the daemon, which each of its operations
/// that reaches beyond it takes, as one interface per capability.
pub trait Daemon: Send + Sync {
    fn spaces(&self) -> &dyn Spaces;
    fn signals(&self) -> &dyn Signals;
    fn scopes(&self) -> &dyn Scopes;
    fn agents(&self) -> &dyn Agents;
    fn links(&self) -> &dyn Links;
    fn pooled_assignees(&self) -> &dyn PooledAssignees;
    fn granted_assignees(&self) -> &dyn GrantedAssignees;
    fn settings(&self) -> &dyn Settings;
    fn registrations(&self) -> &dyn Registrations;
    fn permissions(&self) -> &dyn SpacePermissions;
    fn messages(&self) -> &dyn Messages;
    fn files(&self) -> &dyn Files;
    fn approvals(&self) -> &dyn Approvals;
    fn threads(&self) -> &dyn Threads;
    fn saved(&self) -> &dyn Saved;
    fn queue_view(&self) -> &dyn QueueView;
    fn dispatch(&self) -> &dyn Dispatch;
    /// The app store, whose requests it answers in the background.
    fn apps(self: Arc<Self>) -> Arc<dyn Apps>;
    fn open_items(self: Arc<Self>) -> Arc<dyn OpenItemReads>;
    fn packages(&self) -> &dyn Packages;
    fn global_config(&self) -> &dyn GlobalConfig;
    fn queue(&self) -> &dyn Queue;
    fn cut_off_jobs(&self) -> &dyn CutOffJobs;
    fn pooled_jobs(&self) -> &dyn PooledJobs;
    fn coordinators(&self) -> &dyn Coordinators;
    fn devices(&self) -> &dyn Devices;
    fn seeds(&self) -> &dyn Seeds;
}

/// The clients and devices this machine keeps as the hub, and the
/// connections of devices here.
#[interface]
pub trait Devices: Send + Sync {
    /// As the hub: answer a machine's request of the clients and devices.
    fn keep(&self, keeping: Keeping) -> BoxFuture<'_, Result<Kept>>;

    /// Close the connections here of `devices`, which the hub removed.
    fn hear_revoked(&self, devices: Vec<DeviceId>);
}

/// The spaces of this machine the hub reads.
#[interface]
pub trait Spaces: Send + Sync {
    fn space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>>;

    /// The space `id`, while this machine has it.
    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>>;

    /// The spaces `caller` lists, every space for the user.
    fn listed_spaces<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vec<Space>>>;

    /// The spaces at and below `root`, or every space without one.
    fn spaces_within<'a>(&'a self, root: Option<&'a SpaceId>) -> BoxFuture<'a, Result<Vec<Space>>>;

    fn priority<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Priority>>;

    /// The priority set on the space, none where it has none of its own.
    fn priority_set_on<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Priority>>>;

    /// Whether the user holds the space `id`, which keeps it from removal.
    fn user_holds<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    /// Who receives what is told up from the space `id`: the nearest party
    /// from there up here, a space with an agent or else space 0, or the
    /// machine of the first space above that this machine has not.
    fn receiver_from<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Receiver>>;

    /// The spaces here whose agent runs.
    fn with_agents(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>>;

    /// The branch of each workspace here whose work is not done.
    fn unfinished_branches(&self) -> BoxFuture<'_, Result<HashMap<SpaceId, UnfinishedBranch>>>;
}

/// Who receives what is told up a tree from a space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Receiver {
    /// This machine's party: a space's agent, or space 0, which stands for
    /// the user.
    Here(SpaceId),
    /// The machine of the space, the first above that this machine has
    /// not, where the tree goes on.
    Elsewhere(SpaceId),
}

/// What signals the changes of this machine's agents.
#[interface]
pub trait Signals: Send + Sync {
    /// Changes whenever an agent here starts or ends.
    fn watch_agents(&self) -> tokio::sync::watch::Receiver<u64>;
}

/// The scopes of the callers whose requests the hub forwards.
#[interface]
pub trait Scopes: Send + Sync {
    /// The space whose subtree `caller` takes for `question`, none for one
    /// that takes every space, as the user does.
    fn reach_root<'a>(
        &'a self,
        caller: &'a Caller,
        question: Question,
    ) -> BoxFuture<'a, Result<Option<SpaceId>>>;
}

/// The agents of this machine.
#[interface]
pub trait Agents: Send + Sync {
    /// Who the files `caller` attaches name as attaching them: the agent
    /// whose process tree sends its requests, else the user.
    fn attacher<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Attacher>;

    /// The agents running here, by the space each runs in.
    fn running_agents(&self) -> BoxFuture<'_, Result<Vec<RunningAgent>>>;

    /// The spaces here that `shoal stop --all` stops: those with a running
    /// execution, an agent whose restore is queued or requested, or an
    /// agent launch waiting to start.
    fn stoppable(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>>;

    /// The spaces here whose agent can still report on its own: it runs,
    /// its execution is recorded, or it waits in the agent queue.
    fn working_agent_spaces(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>>;

    /// The spaces here with an agent of their own, which keeps the activity
    /// of the spaces below it from passing further up.
    fn own_agents(&self) -> BoxFuture<'_, Result<OwnAgents>>;

    /// Bring back what the space `id` saved, as `shoal resume` does, once a
    /// hand-over that cancelled its restores left it here after all.
    /// Returns the stopped commands no restored agent receives, each as its
    /// arguments, which the caller tells the user, since no resume reruns
    /// them.
    fn resume_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<Vec<String>>>>;

    /// Forget the restores of the stopped agents of the space `id`, which
    /// leaves this machine, so it does not come back at boot.
    fn cancel_restores<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    /// Set the launch that waits to start the agent of the space `id`, which
    /// leaves this machine, aside as its failed launch, so no boot starts it.
    /// [`Self::resume_space`] queues it again.
    fn set_launch_aside<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;
}

/// The items the spaces of this machine watch.
#[interface]
pub trait Links: Send + Sync {
    /// The spaces here that await the activity of what they follow: an
    /// open PR or a CI run that has not finished, or the runs their own
    /// merge started.
    fn awaiting_activity(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>>;
}

/// As the hub: the assignees of the issues the pooled starts link.
#[interface]
pub trait PooledAssignees: Send + Sync {
    /// As the hub: put the accounts its `[issue] assign` names on the
    /// issues of the pooled start of `space`, named `name`, which the pool
    /// keeps. Each failure alerts the user.
    fn settle_pooled_assignees<'a>(
        &'a self,
        space: &'a SpaceId,
        name: &'a SpaceName,
    ) -> BoxFuture<'a, ()>;

    /// As the hub: take back off the forge what the pooled start `left`
    /// names kept there, once it left the pool without a claim. Each
    /// failure alerts the user.
    fn release_pooled_assignees(&self, left: LeftPool) -> BoxFuture<'_, ()>;
}

/// As a claimer: the assignees a grant carries.
#[interface]
pub trait GrantedAssignees: Send + Sync {
    /// Take on the user's logins `carried` that the grant of the pooled
    /// start of `space` carries, once this machine recorded the space, so
    /// its removal takes them back.
    fn take_on_pooled_assignees<'a>(
        &'a self,
        space: &'a SpaceId,
        carried: Vec<CarriedLogin>,
    ) -> BoxFuture<'a, Result<()>>;
}

/// What a pooled start that left the pool without a claim leaves the hub's
/// machine to take back off the forge, as the links' records held it.
#[derive(Debug, Clone)]
pub struct LeftPool {
    pub space: SpaceId,
    pub name: SpaceName,
    /// The user's logins it stood for, each with its issue's URL.
    pub logins: Vec<(String, String)>,
    /// The issues it linked as assigned.
    pub issues: Vec<ItemRef>,
    /// The origin of its repository, whose config settles them.
    pub origin: Option<String>,
}

/// The settings of the repositories launches start in.
#[interface]
pub trait Settings: Send + Sync {
    /// The settings a launch in the repository `id` starts under, with the
    /// mode and rule files beside the global config.
    fn repository_settings<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<crate::config::Effective>>;

    /// Whether this daemon acts on what the global config sets up for the
    /// machine, such as its hub role.
    fn acts_on_global_config(&self) -> bool;
}

/// The registrations of the repositories a hub's machines share, with
/// their local configs.
#[interface]
pub trait Registrations: Send + Sync {
    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>>;

    /// Register a clone of `url`, which another machine has as `name`.
    fn register_clone(&self, url: String, name: String) -> BoxFuture<'_, Result<Repository>>;

    /// Record that the repository `id` is shared under the clone URL `url`,
    /// or with none, that it is not.
    fn share_repository_as<'a>(
        &'a self,
        id: &'a RepositoryId,
        url: Option<String>,
    ) -> BoxFuture<'a, Result<()>>;

    /// The text of the repository `id`'s local config, none without one.
    fn local_config_text<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Option<String>>>;

    /// Give each repository of `numbers` the number the hub gave it.
    fn take_repository_numbers(
        &self,
        numbers: Vec<RepositoryNumbering>,
    ) -> BoxFuture<'_, Result<()>>;

    /// Make the repository `id`'s local config read `text`, the hub's copy
    /// of it, removing it for none, unless it no longer reads `expected`;
    /// with `keep`, the file it replaces stays as a backup, which is
    /// returned once there was a file to keep.
    fn take_local_config_copy<'a>(
        &'a self,
        id: &'a RepositoryId,
        expected: Option<String>,
        text: Option<String>,
        keep: bool,
    ) -> BoxFuture<'a, Result<Option<PathBuf>>>;
}

/// The permissions of the spaces whose requests the hub forwards and
/// reports.
#[interface]
pub trait SpacePermissions: Send + Sync {
    /// The permissions `caller` acts with in `repository`.
    fn caller_permissions<'a>(
        &'a self,
        caller: &'a Caller,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Permissions>>;

    /// The permissions a chain of modes from the top down gives in
    /// `repository`.
    fn chained_permissions<'a>(
        &'a self,
        chain: &'a [ChainedMode],
        repository: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Permissions>>;

    /// The modes of `space` and the spaces above it, from the top down.
    fn chat_modes<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Vec<ChainedMode>>>;

    /// The permissions of the space `id` in `repository`.
    fn space_permissions<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Permissions>>;
}

/// The messages that reach the agents of spaces here.
#[interface]
pub trait Messages: Send + Sync {
    /// Queue Shoal's `message`, an alert of `kind`, for the agents of the
    /// space `id`, starting their next turn.
    fn message<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>>;

    /// Queue Shoal's `message`, an alert of `kind`, for the agents of the
    /// space `id`, for their next turn or update.
    fn message_next_turn<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>>;

    /// Queue `alert` for the party `id`: a space's agent, or space 0, which
    /// takes only what is `for_user`; `for_user` also says the user receives
    /// it should the space go before its agent reads it. Returns whether
    /// the party took it.
    fn alert<'a>(
        &'a self,
        id: &'a SpaceId,
        alert: NewAlert,
        for_user: bool,
    ) -> BoxFuture<'a, Result<bool>>;
}

/// The files spaces here sent, which this machine keeps copies of.
#[interface]
pub trait Files: Send + Sync {
    /// The records of `files`, which spaces here sent, with the paths of
    /// the copies this machine keeps, in their order; a file whose record
    /// is gone drops out.
    fn kept_copies(&self, files: Vec<SentFile>) -> BoxFuture<'_, Result<Vec<SentFile>>>;
}

/// The approval requests that pass between machines.
#[interface]
pub trait Approvals: Send + Sync {
    /// The approval requests of the space `selector` names, or every one.
    fn approval_requests<'a>(
        &'a self,
        selector: Option<&'a SpaceSelector>,
    ) -> BoxFuture<'a, Result<Vec<ApprovalRequest>>>;

    /// Pass `request` past its decider, whose machine is offline or which
    /// lost its agent or is gone, to the next party above that may decide
    /// it.
    fn pass_past_decider<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>>;
}

/// The threads that pass between machines.
#[interface]
pub trait Threads: Send + Sync {
    /// The open threads that have a post.
    fn open_threads(&self) -> BoxFuture<'_, Result<Vec<Thread>>>;
}

/// What a space's machine reports of its stopped work.
#[interface]
pub trait Saved: Send + Sync {
    /// The stopped work `caller` sees.
    fn saved_summaries<'a>(
        &'a self,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<SavedSummary>>>;
}

/// The agent queue as the user sees it.
#[interface]
pub trait QueueView: Send + Sync {
    /// The agent queue's entries, as the user sees them.
    fn visible_queue(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>>;
}

/// The daemon's own answering of requests, which answers those another
/// machine forwards here as it answers its own callers'.
#[interface]
pub trait Dispatch: Send + Sync {
    /// The frames the daemon answers `request` with.
    fn answer(&self, request: Request) -> BoxFuture<'_, Result<Vec<serde_json::Value>>>;

    /// Answer `request`, whose answer goes on, writing it to `out` as it
    /// comes until either ends, and passing what comes `up` to the daemon;
    /// `started` runs once the answer starts.
    fn stream<'a>(
        &'a self,
        request: Request,
        out: &'a mut Outgoing,
        up: Option<Incoming>,
        started: Box<dyn FnOnce() + Send + 'a>,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The app store, as a member's request of it reaches the hub.
#[interface]
pub trait Apps: Send + Sync {
    /// Answer a member's request `method` of the app store, for the device
    /// `device` it vouches for, with `data` its upload, on `out`, in the
    /// background.
    fn serve_app_request(
        self: Arc<Self>,
        method: AppMethod,
        device: Option<DeviceId>,
        data: Option<Vec<u8>>,
        out: Outgoing,
    ) -> Result<()>;
}

/// The open issues and PRs this machine reads, as the hub, for the
/// members that follow them.
#[interface]
pub trait OpenItemReads: Send + Sync {
    /// Follow the open items of the repository whose origin is `origin`,
    /// which this machine reads while anyone follows them.
    fn follow_open_items(self: Arc<Self>, origin: &str) -> Following;
}

/// The packages of this machine's spaces that an intermittent machine
/// keeps on the hub, and those a machine shutting down hands over.
#[interface]
pub trait Packages: Send + Sync {
    /// What a package of `space` taken now would hold, as a digest that
    /// changes with it.
    fn package_state<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<String>>;

    /// Write a package of `space`, which keeps running here, under its own
    /// ID, to the new file `file`, and the space as the package records it.
    fn write_package<'a>(
        &'a self,
        space: &'a Space,
        file: &'a Path,
    ) -> BoxFuture<'a, Result<RemovedSpace>>;

    /// End `space` here, which another machine took over from the hub's package
    /// while this one was offline. Keeps its work in its removal record and its
    /// branch, and leaves the spaces below it. Returns what opens that work,
    /// for the user to read.
    fn retire_space<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<String>>;

    /// End here the record of the pooled start's space `id`, which a crash
    /// cut off before its launch was queued, removing what its preparation
    /// made and its issues' assignees, as a removal does, and keeping
    /// nothing of it for `shoal restore`. A space a removal cut off already
    /// went; what it kept for a restore goes too.
    fn discard_cut_off_pooled<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    /// How placement reads a start of the agent of `space`, which a
    /// package that records it as `packaged` continues on another machine,
    /// as when this machine shuts down or sleeps; the hub names the caller.
    fn package_start<'a>(
        &'a self,
        space: &'a Space,
        packaged: &'a RemovedSpace,
    ) -> BoxFuture<'a, Result<shoal_protocol::placement::snapshot::Request>>;

    /// Continue here the space `id`, which left the machine named `from`
    /// for `departure`, from the package the hub keeps of it: import it
    /// under its ID, taking it over, and queue its agents' restores. Once
    /// this machine `claimed` it already, it answers once the space is
    /// prepared here.
    fn continue_handed_over<'a>(
        &'a self,
        id: &'a SpaceId,
        from: &'a str,
        continued: (Departure, bool),
    ) -> BoxFuture<'a, Result<()>>;
}

/// The global config the daemon runs under.
#[interface]
pub trait GlobalConfig: Send + Sync {
    /// Load the global files again, as `shoal config reload` does, leaving
    /// the previous settings in place when they do not load.
    fn reload_config(&self) -> BoxFuture<'_, Result<()>>;
}

/// This machine's agent queue, whose room its reports carry.
#[interface]
pub trait Queue: Send + Sync {
    /// What the queue has room for now, without the machine's
    /// repositories.
    fn queue_room(&self) -> BoxFuture<'_, Result<Capacity>>;

    /// What each repository with any asks of this machine, by its ID.
    fn repository_demand(&self) -> BoxFuture<'_, Result<HashMap<RepositoryId, Demand>>>;

    /// Where the pooled start of `space` stands here; none without the
    /// space.
    fn pooled_start<'a>(&'a self, space: &'a SpaceId)
    -> BoxFuture<'a, Result<Option<PooledStart>>>;

    /// Wake the queue's admission, since what it may admit changed, such as
    /// the pooled starts the hub offers this machine.
    fn wake_admission(&self);

    /// Start the waiting `entry` now, regardless of the limits, as `shoal
    /// queue start` does. One admission started already stays as it is.
    fn start_now<'a>(&'a self, entry: &'a QueueEntryId) -> BoxFuture<'a, Result<()>>;
}

/// The seeds this machine keeps of its repositories.
#[interface]
pub trait Seeds: Send + Sync {
    /// Where the seed of `repository` stands against its default branch's
    /// tip; none where it keeps none or has yet to look.
    fn seed_progress(&self, repository: &RepositoryId) -> Option<SeedProgress>;
}

/// Where a repository's seed stands against its default branch's tip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedProgress {
    /// It holds the tip's build under the current settings.
    Current,
    /// It holds another build, and one of the tip waits for its turn.
    Behind,
    /// A build of the tip runs, since `since`.
    Building {
        since: shoal_protocol::time::UnixTime,
    },
    /// The tip's build failed, so it builds nothing until the branch or the
    /// settings change.
    Failed,
}

/// Where the pooled start of a space stands on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PooledStart {
    /// Its launch waits in the queue, or for the space's preparation.
    Queued,
    /// Its agent started.
    Started,
    /// The space is here without its launch or an agent: a start cut off
    /// between recording the space and queueing its launch, or a cancel
    /// that took the launch.
    Unqueued,
}

/// The CI jobs this machine claims from the hub's pool, which its runner
/// queues and runs as its own.
#[interface]
pub trait PooledJobs: Send + Sync {
    /// Whether this machine's runner runs `job` of the repository of
    /// `origin` at all, whatever room it has: it registers the repository,
    /// runs its jobs, has the job's labels and did not pass the job over.
    fn runs_job<'a>(&'a self, origin: &'a str, job: &'a QueuedJob) -> BoxFuture<'a, Result<bool>>;

    /// Queue the job of `task`, which this machine claimed, in the task's
    /// space under its number, unless an earlier run here queued it.
    /// Returns its entry.
    fn queue_claimed_job<'a>(&'a self, task: &'a PooledTask)
    -> BoxFuture<'a, Result<QueueEntryId>>;

    /// Where the job this machine claimed in `space` stands here.
    fn claimed_job<'a>(&'a self, space: &'a SpaceId) -> BoxFuture<'a, Result<ClaimedJob>>;

    /// The entry of the job of `space` while it waits in the queue here.
    fn waiting_job<'a>(&'a self, space: &'a SpaceId)
    -> BoxFuture<'a, Result<Option<QueueEntryId>>>;

    /// Take the job of `space`, which waits in the queue here, out of it
    /// with its space, as this machine gives it back to the pool. Returns
    /// whether it still waited; one admission took meanwhile stays.
    fn drop_claimed_job<'a>(&'a self, space: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;
}

/// Where a job this machine claimed from the pool stands here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimedJob {
    /// Its entry waits in the queue, or its claim here has yet to launch
    /// its runner.
    Waiting,
    /// Its entry waits in the queue while its repository's permit pool is
    /// full, which holds it back here.
    Held,
    /// Its runner launched, so it stays this machine's.
    Started,
    /// Neither its entry nor its space is here: it left the queue, or an
    /// earlier run here never queued it.
    Gone,
}

/// Rerunning the CI jobs that machines asleep or shut down cut off.
#[interface]
pub trait CutOffJobs: Send + Sync {
    /// Rerun `job` on its forge as the user once its run has finished, or
    /// say this machine has no login of the user's for that forge.
    fn rerun_cut_off<'a>(&'a self, job: &'a CutOffJob) -> BoxFuture<'a, Result<CutOffRerun>>;
}

/// The records of other subsystems the hub reads and renumbers in its own
/// connection or transaction, one interface per subsystem. Their methods run
/// on the store's thread, so they are not futures.
pub trait Records: Send + Sync {
    fn spaces(&self) -> &dyn SpaceRecords;
    fn alerts(&self) -> &dyn AlertRecords;
    fn links(&self) -> &dyn LinkRecords;
}

/// The links' records of the issues pooled starts link as assigned, which
/// the pool's transactions keep in step with its records.
#[interface]
pub trait LinkRecords: Send + Sync {
    /// Record that the pooled start of `task` links its issues, in the
    /// repository of its origin.
    fn pool_issues(&self, tx: &Write<'_>, task: &PooledTask) -> Result<()>;

    /// Record that the hub granted the pooled start of `space`, returning
    /// the user's logins Shoal added to its issues, which the grant
    /// carries.
    fn grant_issues(&self, tx: &Write<'_>, space: &SpaceId) -> Result<Vec<CarriedLogin>>;

    /// Hand the assignees of the pooled start of `space` to the machine
    /// that recorded it, forgetting them without taking them off the forge.
    fn hand_over_issues(&self, tx: &Write<'_>, space: &SpaceId) -> Result<()>;

    /// Forget the issues of the pooled start of `task`, which left the pool
    /// without a claim, returning what to take back off the forge, if
    /// anything.
    fn release_issues(&self, tx: &Write<'_>, task: &PooledTask) -> Result<Option<LeftPool>>;
}

/// The spaces' records.
#[interface]
pub trait SpaceRecords: Send + Sync {
    fn parent_id(&self, state: &State, id: &SpaceId) -> Option<SpaceId>;

    /// Every space with a parent, with that parent.
    fn parent_ids(&self, state: &State) -> HashMap<SpaceId, SpaceId>;

    /// The spaces whose parent this machine has not, each with its parent.
    fn below_elsewhere(&self, db: &Read<'_>) -> Result<Vec<(SpaceId, SpaceId)>>;

    /// The first space above the space `id` that this machine has not.
    fn first_absent_above(&self, db: &Read<'_>, id: &SpaceId) -> Result<Option<SpaceId>>;

    /// The numbers this machine holds without a space, as for a removed
    /// space's issue proposals.
    fn reserved_numbers(&self, db: &Read<'_>) -> Result<Vec<SpaceNumber>>;

    /// The removed spaces whose removal records or attached files this
    /// machine keeps.
    fn kept_removed(&self, db: &Read<'_>) -> Result<KeptRemoved>;

    /// The spaces this machine has.
    fn space_ids(&self, db: &Read<'_>) -> Result<HashSet<SpaceId>>;

    /// The name and number of the space `id`, while this machine has it.
    fn space_number(&self, db: &Read<'_>, id: &SpaceId)
    -> Result<Option<(SpaceName, SpaceNumber)>>;

    /// Give the space `id` the number `to` instead of `from`, and its
    /// threads and approval requests with it.
    fn renumber_space(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        from: SpaceNumber,
        to: SpaceNumber,
    ) -> Result<()>;

    /// Give what holds the number `from` without a space, as a removed
    /// space's issue proposals, the number `to`; whether anything did.
    fn renumber_reserved(&self, tx: &Write<'_>, from: SpaceNumber, to: SpaceNumber)
    -> Result<bool>;
}

/// The alerts' records.
#[interface]
pub trait AlertRecords: Send + Sync {
    /// Give the alert `from` the number `to`, and the posts it carried
    /// with it, unless an alert here holds `to`; whether it did.
    fn renumber_alert(&self, tx: &Write<'_>, from: i64, to: i64) -> Result<bool>;
}
