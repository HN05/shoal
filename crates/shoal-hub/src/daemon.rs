use shoal_daemon_base::callers::reach::{Need, Reach};
use shoal_store::{Key, Read, State, Write, watches::Interest};
use std::collections::{BTreeSet, HashMap, HashSet};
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
use shoal_ids::worktree_ids::WorktreeNumber;
use shoal_interface_derive::interface;
use shoal_protocol::approvals::action::{ActionDecision, ActionProposal};
use shoal_protocol::hub::notices::HandBack;
use shoal_protocol::{
    agent::Agent,
    alerts::AlertKind,
    approvals::ApprovalRequest,
    change_log::Sequence,
    config::permissions::Permissions,
    devices::{Keeping, Kept},
    files::{Attacher, SentFile},
    forge::items::reference::ItemRef,
    hub::{
        directory::{KeptRemoved, UnfinishedBranch},
        numbering::RepositoryNumbering,
        packages::Departure,
        pool::{CarriedLogin, PooledTask},
        reruns::{CutOffJob, CutOffRerun, RerunJob},
        routing::ChainedMode,
        worktrees::{WorktreeNumbering, WorktreesReport},
    },
    model::{QueueEntry, QueuedJob, RemovedSpace, Repository, RunningBuild, Space},
    placement::snapshot::{Capacity, Demand, SeedProgress},
    priority::Priority,
    protocol::{AppMethod, Request},
    space_names::SpaceName,
    subscriptions::{
        changes::{Changes, Member},
        cursors::LogId,
    },
    threads::Thread,
};

use crate::streams::{Incoming, Outgoing};

pub trait Daemon: Send + Sync {
    fn spaces(&self) -> &dyn Spaces;
    fn summaries(&self) -> &dyn Summaries;
    fn signals(&self) -> &dyn Signals;
    fn scopes(&self) -> &dyn Scopes;
    fn agents(&self) -> &dyn Agents;
    fn pooled_assignees(&self) -> &dyn PooledAssignees;
    fn granted_assignees(&self) -> &dyn GrantedAssignees;
    fn settings(&self) -> &dyn Settings;
    fn registrations(&self) -> &dyn Registrations;
    fn permissions(&self) -> &dyn SpacePermissions;
    fn messages(&self) -> &dyn Messages;
    fn files(&self) -> &dyn Files;
    fn approvals(&self) -> &dyn Approvals;
    fn queue_view(&self) -> &dyn QueueView;
    fn dispatch(&self) -> &dyn Dispatch;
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
    fn own_records(&self) -> &dyn OwnRecords;
}

/// This machine's protocol records, as its view derives them, which the
/// replicas of other machines copy.
#[interface]
pub trait OwnRecords: Send + Sync {
    /// Each later batch of the view that changes a record.
    fn changes(&self) -> tokio::sync::broadcast::Receiver<Arc<Changes>>;

    /// Every record the view holds now.
    fn snapshot(&self) -> BoxFuture<'_, Result<OwnSnapshot>>;
}

/// The view's records, through the batch `sequence` numbers in `log`.
pub struct OwnSnapshot {
    pub log: LogId,
    pub sequence: Sequence,
    pub members: Vec<Member>,
}

#[interface]
pub trait Devices: Send + Sync {
    fn keep(&self, keeping: Keeping) -> BoxFuture<'_, Result<Kept>>;

    fn hear_revoked(&self, devices: Vec<DeviceId>);
}

#[interface]
pub trait Spaces: Send + Sync {
    fn apply_change(
        &self,
        order: u64,
        opener: shoal_ids::space_ids::SpaceId,
        change: shoal_protocol::hub::notices::ThreadChange,
    ) -> BoxFuture<'_, Result<()>>;

    fn space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>>;

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>>;

    fn listed_spaces<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vec<Space>>>;

    fn spaces_within<'a>(&'a self, root: Option<&'a SpaceId>) -> BoxFuture<'a, Result<Vec<Space>>>;

    fn priority<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Priority>>;

    fn priority_set_on<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Priority>>>;

    /// Where an event for the space `id` goes: the nearest party from `id`
    /// up, or the next one above it when `past_acting`.
    fn receiver_from<'a>(
        &'a self,
        id: &'a SpaceId,
        past_acting: bool,
    ) -> BoxFuture<'a, Result<Receiver>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Receiver {
    Here(SpaceId),
    Elsewhere(shoal_protocol::hub::routing::Onward),
}

#[interface]
pub trait Signals: Send + Sync {
    fn watch_agents(&self) -> tokio::sync::watch::Receiver<u64>;

    /// Changes each time a command may start or stop waiting to run.
    fn watch_waiting_commands(&self) -> tokio::sync::watch::Receiver<u64>;
}

#[interface]
pub trait Scopes: Send + Sync {
    /// The spaces for which `caller` meets `need`.
    fn reach<'a>(&'a self, caller: &'a Caller, need: Need) -> BoxFuture<'a, Result<Reach>>;
}

#[interface]
pub trait Agents: Send + Sync {
    fn attacher<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Attacher>;

    /// Returns the stopped commands no restored agent receives. No resume
    /// reruns them, so the caller tells the user.
    fn resume_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<Vec<String>>>>;

    fn cancel_restores<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    /// No boot starts a launch set aside. [`Self::resume_space`] queues it
    /// again.
    fn set_launch_aside<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait PooledAssignees: Send + Sync {
    fn settle_pooled_assignees<'a>(
        &'a self,
        space: &'a SpaceId,
        name: &'a SpaceName,
    ) -> BoxFuture<'a, ()>;

    fn release_pooled_assignees(&self, left: LeftPool) -> BoxFuture<'_, ()>;
}

#[interface]
pub trait GrantedAssignees: Send + Sync {
    /// Call this once this machine recorded the space, so the space's removal
    /// takes the logins back.
    fn take_on_pooled_assignees<'a>(
        &'a self,
        space: &'a SpaceId,
        carried: Vec<CarriedLogin>,
    ) -> BoxFuture<'a, Result<()>>;
}

#[derive(Debug, Clone)]
pub struct LeftPool {
    pub space: SpaceId,
    pub name: SpaceName,
    pub logins: Vec<(String, String)>,
    pub issues: Vec<ItemRef>,
    pub origin: Option<shoal_protocol::repository::OriginKey>,
}

#[interface]
pub trait Settings: Send + Sync {
    fn repository_settings<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<crate::config::Effective>>;

    fn acts_on_global_config(&self) -> bool;
}

#[interface]
pub trait Registrations: Send + Sync {
    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>>;

    fn register_clone(&self, url: String, name: String) -> BoxFuture<'_, Result<Repository>>;

    /// Read every repository's origin and record those that changed. A read
    /// that fails or outlasts its limit keeps the recorded origin.
    fn read_origins(&self) -> BoxFuture<'_, ()>;

    fn share_repository_as<'a>(
        &'a self,
        id: &'a RepositoryId,
        url: Option<String>,
    ) -> BoxFuture<'a, Result<()>>;

    fn shared_repository_config_text<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Option<String>>>;

    fn take_repository_numbers(
        &self,
        numbers: Vec<RepositoryNumbering>,
    ) -> BoxFuture<'_, Result<()>>;

    /// Make the repository `id`'s shared config read `text`, the hub's copy
    /// of it, removing it for none, unless it no longer reads `expected`;
    /// with `keep`, the file it replaces stays as a backup, which is
    /// returned once there was a file to keep.
    fn take_repository_config_copy<'a>(
        &'a self,
        id: &'a RepositoryId,
        expected: Option<String>,
        text: Option<String>,
        keep: bool,
    ) -> BoxFuture<'a, Result<Option<PathBuf>>>;
}

#[interface]
pub trait SpacePermissions: Send + Sync {
    fn caller_permissions<'a>(
        &'a self,
        caller: &'a Caller,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Permissions>>;

    fn chained_permissions<'a>(
        &'a self,
        chain: &'a [ChainedMode],
        repository: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Permissions>>;

    fn chat_modes<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Vec<ChainedMode>>>;

    fn space_permissions<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Permissions>>;
}

#[interface]
pub trait Messages: Send + Sync {
    fn message<'a>(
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

#[interface]
pub trait Files: Send + Sync {
    fn kept_copies(&self, files: Vec<SentFile>) -> BoxFuture<'_, Result<Vec<SentFile>>>;
}

#[interface]
pub trait Approvals: Send + Sync {
    fn action_decision(&self, proposal: ActionProposal) -> BoxFuture<'_, Result<ActionDecision>>;

    fn pass_past_decider<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>>;

    /// Pass `request` on past its decider, which no machine lists any more.
    fn pass_past_removed_decider<'a>(
        &'a self,
        request: &'a ApprovalRequest,
    ) -> BoxFuture<'a, Result<()>>;

    /// Give the request `refused` names back to this machine's user, since
    /// its decider on another machine refused its announcement.
    fn hand_back_refused(&self, refused: HandBack) -> BoxFuture<'_, Result<()>>;
}

/// What other machines read of this machine's spaces, one space at a time.
#[interface]
pub trait Summaries: Send + Sync {
    /// Each routed to the spaces whose facts read what changed.
    fn summary_interests(&self) -> Vec<Interest>;

    /// The spaces whose agents or commands this daemon tracks in memory,
    /// which change without a commit.
    fn tracked_spaces(&self) -> BoxFuture<'_, BTreeSet<SpaceId>>;

    /// The facts of each space `among` names, or of every space. A space
    /// that is gone has none.
    fn space_facts<'a>(
        &'a self,
        among: Option<&'a BTreeSet<SpaceId>>,
    ) -> BoxFuture<'a, Result<Vec<SpaceFacts>>>;
}

/// What a space's summary reads of this machine's subsystems.
#[derive(Debug, Clone)]
pub struct SpaceFacts {
    /// As listings show it, with its coordinator's turn state.
    pub space: Space,
    pub parent: SpaceId,
    /// Whether it has agents saved for `shoal resume`.
    pub saved: bool,
    /// The open threads it numbers.
    pub threads: Vec<Thread>,
    /// Its pending approval requests.
    pub approvals: Vec<ApprovalRequest>,
    /// The agent that runs there, while one runs that Shoal did not stop.
    pub running: Option<Agent>,
    pub stoppable: bool,
    pub works: bool,
    pub awaits_activity: bool,
    /// Whether it has saved watches.
    pub watches: bool,
    pub own_agent: bool,
    pub agent: bool,
    /// Its entries in the agent queue.
    pub queued: Vec<QueueEntry>,
    /// The commands, seed builds and CI jobs this machine runs in it.
    pub builds: Vec<RunningBuild>,
    pub unfinished: Option<UnfinishedBranch>,
    /// The priority set on it, if any.
    pub priority: Option<shoal_protocol::priority::Priority>,
}

#[interface]
pub trait QueueView: Send + Sync {
    fn visible_queue(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>>;
}

#[interface]
pub trait Dispatch: Send + Sync {
    fn answer(&self, request: Request) -> BoxFuture<'_, Result<Vec<serde_json::Value>>>;

    fn stream<'a>(
        &'a self,
        request: Request,
        out: &'a mut Outgoing,
        up: Option<Incoming>,
        started: Box<dyn FnOnce() + Send + 'a>,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Apps: Send + Sync {
    fn serve_app_request(
        self: Arc<Self>,
        method: AppMethod,
        device: Option<DeviceId>,
        data: Option<Vec<u8>>,
        out: Outgoing,
    ) -> Result<()>;
}

#[interface]
pub trait OpenItemReads: Send + Sync {
    fn follow_open_items(self: Arc<Self>, origin: &str) -> Following;
}

#[interface]
pub trait Packages: Send + Sync {
    fn package_state<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<String>>;

    /// Those of `spaces` still preparing whose packages carry the inputs
    /// of their preparation.
    fn carried_preparations<'a>(
        &'a self,
        spaces: &'a [Space],
    ) -> BoxFuture<'a, Result<HashSet<SpaceId>>>;

    fn write_package<'a>(
        &'a self,
        space: &'a Space,
        file: &'a Path,
    ) -> BoxFuture<'a, Result<RemovedSpace>>;

    /// End the copy of `space` here, which another machine took over,
    /// handing its work on to that machine where it `changed` after the
    /// package the takeover went by, unless a move under way takes it.
    fn retire_space<'a>(
        &'a self,
        space: &'a Space,
        changed: bool,
    ) -> BoxFuture<'a, Result<shoal_protocol::hub::packages::Retirement>>;

    /// A crash cut the space off before its launch was queued, so nothing of
    /// it stays for `shoal restore`. A space a removal cut off already
    /// went; what it kept for a restore goes too.
    fn discard_cut_off_pooled<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    fn package_start<'a>(
        &'a self,
        space: &'a Space,
        packaged: &'a RemovedSpace,
    ) -> BoxFuture<'a, Result<shoal_protocol::hub::packages::PackageStart>>;

    /// Once this machine `claimed` the space already, this answers once the
    /// space is prepared here.
    fn continue_handed_over<'a>(
        &'a self,
        id: &'a SpaceId,
        from: &'a str,
        continued: (Departure, bool),
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait GlobalConfig: Send + Sync {
    fn reload_config(&self) -> BoxFuture<'_, Result<()>>;
}

#[interface]
pub trait Queue: Send + Sync {
    fn queue_room(&self) -> BoxFuture<'_, Result<Capacity>>;

    fn repository_demand(&self) -> BoxFuture<'_, Result<HashMap<RepositoryId, Demand>>>;

    fn pooled_start<'a>(&'a self, space: &'a SpaceId)
    -> BoxFuture<'a, Result<Option<PooledStart>>>;

    fn wake_admission(&self);

    /// Admit what the queue has room for now, as one whole admission.
    fn admit_now(&self) -> BoxFuture<'_, Result<()>>;

    /// An admission that started already stays as it is.
    fn start_now<'a>(&'a self, entry: &'a QueueEntryId) -> BoxFuture<'a, Result<()>>;

    /// Admit the waiting agents of `space`, whose hand-over this machine won
    /// from the hub's pool, into the slot its claim holds, as far as
    /// admission's holds allow. Returns whether none still waits.
    fn start_won<'a>(&'a self, space: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;
}

/// The seeds this machine keeps of its repositories.
#[interface]
pub trait Seeds: Send + Sync {
    /// Where the seed of each warmed cache of `repository` stands against
    /// its default branch's tip, by cache; none for a cache whose seed it
    /// keeps none of or has yet to look at.
    fn seed_progress(&self, repository: &RepositoryId) -> Vec<(String, SeedProgress)>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PooledStart {
    Queued,
    Started,
    /// The space is here without its launch or an agent: a start cut off
    /// between recording the space and queueing its launch, or a cancel
    /// that took the launch.
    Unqueued,
}

#[interface]
pub trait PooledJobs: Send + Sync {
    fn runs_job<'a>(
        &'a self,
        origin: &'a shoal_protocol::repository::OriginKey,
        job: &'a QueuedJob,
    ) -> BoxFuture<'a, Result<bool>>;

    fn queue_claimed_job<'a>(&'a self, task: &'a PooledTask)
    -> BoxFuture<'a, Result<QueueEntryId>>;

    fn claimed_job<'a>(&'a self, space: &'a SpaceId) -> BoxFuture<'a, Result<ClaimedJob>>;

    fn waiting_job<'a>(&'a self, space: &'a SpaceId)
    -> BoxFuture<'a, Result<Option<QueueEntryId>>>;

    /// Returns whether the job still waited. One an admission took meanwhile
    /// stays.
    fn drop_claimed_job<'a>(&'a self, space: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimedJob {
    Waiting,
    Held,
    Started,
    Gone,
}

#[interface]
pub trait CutOffJobs: Send + Sync {
    fn rerun_cut_off<'a>(&'a self, job: &'a CutOffJob) -> BoxFuture<'a, Result<CutOffRerun>>;

    /// Report `job` to the spaces here that follow its run, PR or branch.
    fn report_rerun<'a>(&'a self, job: &'a RerunJob) -> BoxFuture<'a, Result<()>>;
}

/// Their methods run
/// on the store's thread, so they are not futures.
pub trait Records: Send + Sync {
    fn spaces(&self) -> &dyn SpaceRecords;
    fn worktrees(&self) -> &dyn WorktreeRecords;
    fn alerts(&self) -> &dyn AlertRecords;
    fn waiting(&self) -> &dyn WaitingRecords;
    fn links(&self) -> &dyn LinkRecords;
}

#[interface]
pub trait LinkRecords: Send + Sync {
    fn pool_issues(&self, tx: &Write<'_>, task: &PooledTask) -> Result<()>;

    fn grant_issues(&self, tx: &Write<'_>, space: &SpaceId) -> Result<Vec<CarriedLogin>>;

    fn hand_over_issues(&self, tx: &Write<'_>, space: &SpaceId) -> Result<()>;

    fn release_issues(&self, tx: &Write<'_>, task: &PooledTask) -> Result<Option<LeftPool>>;
}

#[interface]
pub trait SpaceRecords: Send + Sync {
    fn parent_id(&self, state: &State, id: &SpaceId) -> Result<SpaceId>;

    fn below_elsewhere(&self, db: &Read<'_>) -> Result<Vec<(SpaceId, SpaceId)>>;

    fn first_absent_above(&self, db: &Read<'_>, id: &SpaceId) -> Result<Option<SpaceId>>;

    fn reserved_numbers(&self, db: &Read<'_>) -> Result<Vec<SpaceNumber>>;

    fn kept_removed(&self, db: &Read<'_>) -> Result<KeptRemoved>;

    /// What [`Self::reserved_numbers`], [`Self::kept_removed`] and
    /// [`Self::space_ids`] read.
    fn hold_interests(&self) -> Vec<Interest>;

    fn space_ids(&self, state: &State) -> HashSet<SpaceId>;

    fn space_number(&self, db: &Read<'_>, id: &SpaceId)
    -> Result<Option<(SpaceName, SpaceNumber)>>;

    fn renumber_space(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        from: SpaceNumber,
        to: SpaceNumber,
    ) -> Result<()>;

    fn renumber_reserved(&self, tx: &Write<'_>, from: SpaceNumber, to: SpaceNumber)
    -> Result<bool>;
}

#[interface]
pub trait WorktreeRecords: Send + Sync {
    fn report(&self, state: &State) -> WorktreesReport;

    /// What [`Self::report`] reads.
    fn interests(&self) -> Vec<Interest>;

    /// Take the hub's numbers, and return the worktrees whose number changed.
    fn take_numbers(
        &self,
        tx: &Write<'_>,
        numbering: &WorktreeNumbering,
    ) -> Vec<RenumberedWorktree>;

    fn forget_numbers(&self, tx: &Write<'_>);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenumberedWorktree {
    pub from: WorktreeNumber,
    pub to: WorktreeNumber,
    /// Those with access to it.
    pub spaces: Vec<SpaceId>,
}

#[interface]
pub trait AlertRecords: Send + Sync {
    fn renumber_alert(&self, tx: &Write<'_>, from: i64, to: i64) -> Result<bool>;
}

#[interface]
pub trait WaitingRecords: Send + Sync {
    fn interests(&self) -> Vec<Interest>;
    fn decided_by(&self, state: &State, space: &SpaceId) -> Vec<Key>;
    fn threads_involving(&self, state: &State, space: &SpaceId) -> Vec<i64>;
    fn pending_requests(
        &self,
        read: &Read<'_>,
        keys: Option<&HashSet<Key>>,
    ) -> Result<Vec<ApprovalRequest>>;
    fn waiting_threads(&self, read: &Read<'_>, ids: Option<&HashSet<i64>>) -> Result<Vec<Thread>>;
}
