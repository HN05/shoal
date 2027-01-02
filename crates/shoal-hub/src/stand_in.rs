use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, bail};
use shoal_core::config::Config;
use shoal_daemon_base::{
    Absent,
    alerts::NewAlert,
    claims::Claims,
    config_state::ConfigState,
    gates::Gates,
    notifications::{Coordinators, Notifications, UserAlone},
};
use shoal_ids::member_ids::MemberId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    files::SentFile,
    hub::reruns::{CutOffRerun, RerunJob},
    model::{Repository, Space},
    paths::Paths,
    placement::snapshot::{Capacity, Launches, Mode, SeedProgress, Weight},
};

use crate::{
    Hub,
    daemon::{
        Agents, AlertRecords, Approvals, Apps, CutOffJobs, Daemon, Devices, Dispatch, Files,
        GlobalConfig, GrantedAssignees, LinkRecords, Messages, OpenItemReads, Packages,
        PooledAssignees, PooledJobs, Queue, QueueView, Records, Registrations, Scopes, Seeds,
        Settings, Signals, SpacePermissions, SpaceRecords, Spaces, Summaries, WorktreeRecords,
    },
};

mod agents;
mod alert_records;
pub(crate) mod approvals;
mod cut_off_jobs;
mod files;
mod global_config;
pub(crate) mod links;
mod messages;
pub(crate) mod own_records;
mod packages;
mod permissions;
mod queue;
mod queue_view;
mod registrations;
mod seeds;
mod settings;
mod signals;
mod space_records;
mod spaces;
pub(crate) mod summaries;
mod worktree_records;

pub(crate) const HANG: Duration = Duration::from_secs(60);

pub(crate) async fn hub(root: &tempfile::TempDir, config: Config) -> Arc<Hub> {
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.sqlite3"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    let signals = Arc::new(shoal_daemon_base::signals::Signals::default());
    Arc::new(Hub::new(
        store.clone(),
        signals.clone(),
        Arc::new(Gates::default()),
        Default::default(),
        Arc::new(Claims::new(store.clone(), signals)),
        Arc::new(ConfigState::new(config, Default::default())),
        Arc::new(Notifications::new(store)),
        Paths::for_test(root.path()),
        Arc::new(SuppliedRecords),
        shoal_http::Client::new(&Default::default()).unwrap(),
        Default::default(),
        Default::default(),
        shoal_core::host_readings::HostReadings::fixed(),
    ))
}

pub(crate) fn describe(hub: &Hub, member: &MemberId, agents: &[&str]) {
    let capacity = Capacity {
        launches: launching(agents),
        ..Capacity::default()
    };
    let report = shoal_protocol::hub::directory::Report::Changes {
        changed: Vec::new(),
        removed: Vec::new(),
    };
    hub.capacities.keep(
        (member, hub.links.token(member)),
        &report,
        Some(capacity),
        None,
    );
}

pub(crate) fn launching(agents: &[&str]) -> Launches {
    let mode = |name: &str, worktree, repository, weight| Mode {
        name: name.into(),
        worktree,
        branch: true,
        repository,
        label: None,
        weight,
        without_outputs: false,
    };
    Launches {
        agents: agents.iter().map(|agent| (*agent).to_owned()).collect(),
        default_agent: None,
        modes: vec![
            mode("worker", true, true, Weight::Heavy),
            mode("plan", false, true, Weight::Light),
            mode("chat", false, false, Weight::Light),
        ],
    }
}

pub(crate) struct StandIn {
    recorded: Recorded,
    spaces: Box<dyn Spaces>,
    signals: Box<dyn Signals>,
    scopes: Box<dyn Scopes>,
    agents: Box<dyn Agents>,
    settings: Box<dyn Settings>,
    registrations: Box<dyn Registrations>,
    permissions: Box<dyn SpacePermissions>,
    messages: Box<dyn Messages>,
    files: Box<dyn Files>,
    approvals: Box<dyn Approvals>,
    summaries: Box<dyn Summaries>,
    queue_view: Box<dyn QueueView>,
    dispatch: Box<dyn Dispatch>,
    apps: Arc<dyn Apps>,
    open_items: Arc<dyn OpenItemReads>,
    packages: Box<dyn Packages>,
    global_config: Box<dyn GlobalConfig>,
    queue: Box<dyn Queue>,
    cut_off_jobs: Box<dyn CutOffJobs>,
    pooled_jobs: Box<dyn PooledJobs>,
    coordinators: Box<dyn Coordinators>,
    devices: Box<dyn Devices>,
    seeds: Box<dyn Seeds>,
    pooled_assignees: Box<dyn PooledAssignees>,
    granted_assignees: Box<dyn GrantedAssignees>,
    own_records: Box<dyn crate::daemon::OwnRecords>,
}

impl Default for StandIn {
    fn default() -> Self {
        Self::recorded(Recorded::default())
    }
}

#[derive(Clone)]
pub(crate) struct Registered {
    pub repository: Repository,
    pub local_config: Option<String>,
}

impl StandIn {
    fn recorded(recorded: Recorded) -> Self {
        Self {
            spaces: Box::new(Absent),
            signals: Box::new(Absent),
            scopes: Box::new(Absent),
            agents: Box::new(recorded.clone()),
            settings: Box::new(recorded.clone()),
            registrations: Box::new(recorded.clone()),
            permissions: Box::new(Absent),
            messages: Box::new(Absent),
            files: Box::new(recorded.clone()),
            approvals: Box::new(Absent),
            summaries: Box::new(Absent),
            queue_view: Box::new(Absent),
            dispatch: Box::new(Absent),
            apps: Arc::new(Absent),
            open_items: Arc::new(Absent),
            packages: Box::new(Absent),
            global_config: Box::new(Absent),
            queue: Box::new(Absent),
            cut_off_jobs: Box::new(recorded.clone()),
            pooled_jobs: Box::new(Absent),
            coordinators: Box::new(Absent),
            devices: Box::new(Absent),
            seeds: Box::new(recorded.clone()),
            pooled_assignees: Box::new(Absent),
            granted_assignees: Box::new(Absent),
            own_records: Box::new(Absent),
            recorded,
        }
    }

    pub(crate) fn registering(registered: Vec<Registered>) -> Self {
        Self::recorded(Recorded(Arc::new(State {
            registered: Mutex::new(registered),
            ..State::default()
        })))
    }

    pub(crate) fn keeping(kept: Vec<SentFile>) -> Self {
        Self::recorded(Recorded(Arc::new(State {
            kept,
            ..State::default()
        })))
    }

    pub(crate) fn unreadable_facts(error: &str) -> Self {
        Self {
            signals: Box::new(signals::Quiet::default()),
            summaries: Box::new(summaries::Unreadable(error.to_owned())),
            queue: Box::new(queue::Idle),
            ..Self::default().without_spaces()
        }
    }

    pub(crate) fn reporting(
        agents: tokio::sync::watch::Receiver<u64>,
        measured: tokio::sync::watch::Sender<usize>,
    ) -> Self {
        Self {
            signals: Box::new(signals::Watched(agents)),
            agents: Box::new(agents::NoAgents),
            queue_view: Box::new(queue_view::EmptyQueue),
            summaries: Box::new(summaries::NoFacts),
            approvals: Box::new(approvals::NoApprovals),
            queue: Box::new(queue::Measured(measured)),
            ..Self::default().without_spaces()
        }
    }

    /// A machine whose spaces' facts `recorded` holds.
    pub(crate) fn summarizing(
        recorded: Arc<summaries::Recorded>,
        agents: tokio::sync::watch::Receiver<u64>,
        measured: tokio::sync::watch::Sender<usize>,
    ) -> Self {
        Self {
            summaries: Box::new(summaries::Recording(recorded)),
            permissions: Box::new(permissions::Unknown),
            ..Self::reporting(agents, measured)
        }
    }

    pub(crate) fn register(&self, registered: Registered) {
        self.recorded.registered.lock().unwrap().push(registered);
    }

    pub(crate) fn measuring(
        self,
        agents: tokio::sync::watch::Receiver<u64>,
        measured: tokio::sync::watch::Sender<usize>,
    ) -> Self {
        Self {
            signals: Box::new(signals::Watched(agents)),
            queue: Box::new(queue::Measured(measured)),
            ..self
        }
    }

    pub(crate) fn without_spaces(self) -> Self {
        Self {
            spaces: Box::new(spaces::NoSpaces),
            ..self
        }
    }

    pub(crate) fn telling_user(self, notifications: &Arc<Notifications>) -> Self {
        Self {
            messages: Box::new(messages::UserAlerts(notifications.clone())),
            coordinators: Box::new(UserAlone(notifications.clone())),
            ..self
        }
    }

    pub(crate) fn handing_back(self, approvals: approvals::HandingBack) -> Self {
        Self {
            approvals: Box::new(approvals),
            ..self
        }
    }

    pub(crate) fn queueing(
        self,
        queue: impl Queue + 'static,
        jobs: impl PooledJobs + 'static,
    ) -> Self {
        Self {
            queue: Box::new(queue),
            pooled_jobs: Box::new(jobs),
            ..self
        }
    }

    pub(crate) fn viewing(self, view: own_records::OwnView) -> Self {
        Self {
            own_records: Box::new(view),
            ..self
        }
    }

    pub(crate) fn reloading(self) -> Self {
        Self {
            global_config: Box::new(global_config::Reloads),
            ..self
        }
    }

    /// A machine that has `space`, whose agent's alerts [`Self::alerts`]
    /// lists.
    pub(crate) fn having(self, space: Space) -> Self {
        Self {
            spaces: Box::new(spaces::Finds(space)),
            messages: Box::new(messages::Agents(self.recorded.clone())),
            ..self
        }
    }

    /// A machine that has `space` alone, which a move under way takes.
    pub(crate) fn moving(self, space: Space) -> Self {
        Self {
            spaces: Box::new(spaces::Finds(space)),
            packages: Box::new(packages::Moving),
            ..self
        }
    }

    pub(crate) fn continuing(self, continued: Arc<Mutex<Vec<SpaceId>>>) -> Self {
        Self {
            packages: Box::new(packages::Continues(Some(continued))),
            spaces: Box::new(spaces::NoSpaces),
            ..self
        }
    }

    pub(crate) fn continuing_none(self) -> Self {
        Self {
            packages: Box::new(packages::Continues(None)),
            spaces: Box::new(spaces::NoSpaces),
            ..self
        }
    }

    pub(crate) fn package_state(self, state: &'static str) -> Self {
        Self {
            packages: Box::new(packages::Unchanged(state)),
            ..self
        }
    }

    pub(crate) fn alerts(&self) -> Vec<(SpaceId, NewAlert)> {
        self.recorded.alerts.lock().unwrap().clone()
    }

    pub(crate) fn resumed(&self) -> Vec<SpaceId> {
        self.recorded.resumed.lock().unwrap().clone()
    }

    pub(crate) fn cancelled(&self) -> Vec<SpaceId> {
        self.recorded.cancelled.lock().unwrap().clone()
    }

    pub(crate) fn refuse_writes(&self, id: &RepositoryId, refuse: bool) {
        let mut refusing = self.recorded.refusing.lock().unwrap();
        match refuse {
            true => refusing.insert(id.clone()),
            false => refusing.remove(id),
        };
    }

    /// The reruns reported to the spaces here.
    pub(crate) fn reran(&self) -> Vec<RerunJob> {
        self.recorded.reran.lock().unwrap().clone()
    }

    pub(crate) fn rerun_finds(&self, rerun: CutOffRerun) {
        *self.recorded.rerun.lock().unwrap() = Some(rerun);
    }

    pub(crate) fn registered(&self) -> Vec<Registered> {
        self.recorded.registered()
    }

    /// Have a read of `repository`'s checkout find `origin`.
    pub(crate) fn origin_reads(&self, repository: &RepositoryId, origin: &str) {
        let mut origins = self.recorded.origins.lock().unwrap();
        origins.insert(repository.clone(), origin.to_owned());
    }

    /// Have the seed of `repository`'s `cache` stand at `progress`.
    pub(crate) fn seed_stands(
        &self,
        (repository, cache): (&RepositoryId, &str),
        progress: SeedProgress,
    ) {
        let mut seeds = self.recorded.seeds.lock().unwrap();
        seeds.insert((repository.clone(), cache.to_owned()), progress);
    }
}

#[derive(Clone, Default)]
pub(crate) struct Recorded(Arc<State>);

#[derive(Default)]
pub(crate) struct State {
    registered: Mutex<Vec<Registered>>,
    refusing: Mutex<HashSet<RepositoryId>>,
    kept: Vec<SentFile>,
    rerun: Mutex<Option<CutOffRerun>>,
    reran: Mutex<Vec<RerunJob>>,
    resumed: Mutex<Vec<SpaceId>>,
    cancelled: Mutex<Vec<SpaceId>>,
    alerts: Mutex<Vec<(SpaceId, NewAlert)>>,
    /// Where the seed of each repository stands.
    seeds: Mutex<std::collections::BTreeMap<(RepositoryId, String), SeedProgress>>,
    /// The origin a read of each repository's checkout finds.
    origins: Mutex<std::collections::HashMap<RepositoryId, String>>,
}

impl std::ops::Deref for Recorded {
    type Target = State;

    fn deref(&self) -> &State {
        &self.0
    }
}

impl State {
    fn registered(&self) -> Vec<Registered> {
        self.registered.lock().unwrap().clone()
    }

    fn change(&self, id: &RepositoryId, change: impl FnOnce(&mut Registered)) -> Result<()> {
        let mut registered = self.registered.lock().unwrap();
        let found = registered.iter_mut().find(|r| &r.repository.id == id);
        let Some(found) = found else {
            bail!("the stand-in daemon has no repository {id}");
        };
        change(found);
        Ok(())
    }

    fn local_config(&self, id: &RepositoryId) -> Result<Option<String>> {
        let registered = self.registered.lock().unwrap();
        let found = registered.iter().find(|r| &r.repository.id == id);
        match found {
            Some(found) => Ok(found.local_config.clone()),
            None => bail!("the stand-in daemon has no repository {id}"),
        }
    }
}

impl Daemon for StandIn {
    fn spaces(&self) -> &dyn Spaces {
        &*self.spaces
    }

    fn summaries(&self) -> &dyn Summaries {
        &*self.summaries
    }

    fn signals(&self) -> &dyn Signals {
        &*self.signals
    }

    fn scopes(&self) -> &dyn Scopes {
        &*self.scopes
    }

    fn agents(&self) -> &dyn Agents {
        &*self.agents
    }

    fn settings(&self) -> &dyn Settings {
        &*self.settings
    }

    fn registrations(&self) -> &dyn Registrations {
        &*self.registrations
    }

    fn permissions(&self) -> &dyn SpacePermissions {
        &*self.permissions
    }

    fn messages(&self) -> &dyn Messages {
        &*self.messages
    }

    fn files(&self) -> &dyn Files {
        &*self.files
    }

    fn approvals(&self) -> &dyn Approvals {
        &*self.approvals
    }

    fn queue_view(&self) -> &dyn QueueView {
        &*self.queue_view
    }

    fn dispatch(&self) -> &dyn Dispatch {
        &*self.dispatch
    }

    fn apps(self: Arc<Self>) -> Arc<dyn Apps> {
        self.apps.clone()
    }

    fn open_items(self: Arc<Self>) -> Arc<dyn OpenItemReads> {
        self.open_items.clone()
    }

    fn packages(&self) -> &dyn Packages {
        &*self.packages
    }

    fn global_config(&self) -> &dyn GlobalConfig {
        &*self.global_config
    }

    fn queue(&self) -> &dyn Queue {
        &*self.queue
    }

    fn cut_off_jobs(&self) -> &dyn CutOffJobs {
        &*self.cut_off_jobs
    }

    fn pooled_jobs(&self) -> &dyn PooledJobs {
        &*self.pooled_jobs
    }

    fn coordinators(&self) -> &dyn Coordinators {
        &*self.coordinators
    }

    fn devices(&self) -> &dyn Devices {
        &*self.devices
    }

    fn seeds(&self) -> &dyn Seeds {
        &*self.seeds
    }

    fn own_records(&self) -> &dyn crate::daemon::OwnRecords {
        &*self.own_records
    }

    fn pooled_assignees(&self) -> &dyn PooledAssignees {
        &*self.pooled_assignees
    }

    fn granted_assignees(&self) -> &dyn GrantedAssignees {
        &*self.granted_assignees
    }
}

pub(crate) struct SuppliedRecords;

impl Records for SuppliedRecords {
    fn waiting(&self) -> &dyn crate::daemon::WaitingRecords {
        &Absent
    }

    fn spaces(&self) -> &dyn SpaceRecords {
        &space_records::NoSpaceRecords
    }

    fn worktrees(&self) -> &dyn WorktreeRecords {
        &worktree_records::NoWorktrees
    }

    fn alerts(&self) -> &dyn AlertRecords {
        &alert_records::Stored
    }

    fn links(&self) -> &dyn LinkRecords {
        &links::NoPooledIssues
    }
}
