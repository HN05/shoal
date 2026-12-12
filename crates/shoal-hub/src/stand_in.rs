//! The stand-ins for the rest of the daemon, which the tests of the hub's
//! own operations build the service over. Each interface is `Absent` unless
//! the fixture's records stand in for it.
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, bail};
use shoal_core::config::Config;
use shoal_daemon_base::{
    Absent,
    claims::Claims,
    config_state::ConfigState,
    gates::Gates,
    notifications::{Coordinators, Notifications},
};
use shoal_ids::member_ids::MemberId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    files::SentFile,
    hub::reruns::CutOffRerun,
    model::Repository,
    paths::Paths,
    placement::snapshot::{Capacity, Launches, Mode, Weight},
};

use crate::{
    Hub,
    daemon::{
        Agents, AlertRecords, Approvals, Apps, CutOffJobs, Daemon, Devices, Dispatch, Files,
        GlobalConfig, GrantedAssignees, LinkRecords, Links, Messages, OpenItemReads, Packages,
        PooledAssignees, PooledJobs, Queue, QueueView, Records, Registrations, Saved, Scopes,
        SeedProgress, Seeds, Settings, Signals, SpacePermissions, SpaceRecords, Spaces, Threads,
    },
};

mod agents;
mod alert_records;
mod approvals;
mod cut_off_jobs;
mod files;
mod global_config;
pub(crate) mod links;
mod messages;
mod packages;
mod queue;
mod queue_view;
mod registrations;
mod saved;
mod seeds;
mod settings;
mod signals;
mod space_records;
mod spaces;
mod threads;

/// How long a test waits for what should come at once before it fails, a
/// guard against hanging, not a limit it tests.
pub(crate) const HANG: Duration = Duration::from_secs(60);

/// The service over a store in `root` and the global `config`, whose
/// operations take [`StandIn`] for the daemon.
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
    ))
}

/// Keep a report from the machine `member` that it can launch `agents`
/// outside a repository, with no room for lasting work.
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

/// Settings that launch `agents`, in the heavy `worker` and the light
/// `plan` in a repository, and the light `chat` without one.
pub(crate) fn launching(agents: &[&str]) -> Launches {
    let mode = |name: &str, worktree, repository, weight| Mode {
        name: name.into(),
        worktree,
        branch: true,
        repository,
        label: None,
        weight,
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

/// The rest of the daemon: the repositories a test registers and the files
/// it keeps here, with one stand-in per interface.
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
    threads: Box<dyn Threads>,
    saved: Box<dyn Saved>,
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
    links: Box<dyn Links>,
    pooled_assignees: Box<dyn PooledAssignees>,
    granted_assignees: Box<dyn GrantedAssignees>,
}

impl Default for StandIn {
    fn default() -> Self {
        Self::recorded(Recorded::default())
    }
}

/// A repository a test registers with the stand-in, with the text of its
/// local config.
#[derive(Clone)]
pub(crate) struct Registered {
    pub repository: Repository,
    pub local_config: Option<String>,
}

impl StandIn {
    /// The stand-ins of what `recorded` holds for the registrations, their
    /// settings, the kept files and the reruns of cut-off jobs, and `Absent`
    /// for the rest.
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
            threads: Box::new(Absent),
            saved: Box::new(Absent),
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
            links: Box::new(Absent),
            pooled_assignees: Box::new(Absent),
            granted_assignees: Box::new(Absent),
            recorded,
        }
    }

    /// A stand-in with `registered` repositories.
    pub(crate) fn registering(registered: Vec<Registered>) -> Self {
        Self::recorded(Recorded(Arc::new(State {
            registered: Mutex::new(registered),
            ..State::default()
        })))
    }

    /// A stand-in that keeps the files `kept` here.
    pub(crate) fn keeping(kept: Vec<SentFile>) -> Self {
        Self::recorded(Recorded(Arc::new(State {
            kept,
            ..State::default()
        })))
    }

    /// A stand-in on a machine with nothing to report whose approval
    /// requests fail to read with `error`.
    pub(crate) fn unreadable_approvals(error: &str) -> Self {
        Self {
            signals: Box::new(signals::Quiet::default()),
            saved: Box::new(saved::NothingSaved),
            threads: Box::new(threads::NoThreads),
            approvals: Box::new(approvals::Unreadable(error.to_owned())),
            queue: Box::new(queue::Idle),
            ..Self::default().without_spaces()
        }
    }

    /// A stand-in on a machine with nothing to report but its
    /// registrations, whose agents start or end as `agents` says, and which
    /// counts each measurement of its capacity in `measured`.
    pub(crate) fn reporting(
        agents: tokio::sync::watch::Receiver<u64>,
        measured: tokio::sync::watch::Sender<usize>,
    ) -> Self {
        Self {
            signals: Box::new(signals::Watched(agents)),
            agents: Box::new(agents::NoAgents),
            links: Box::new(links::FollowsNothing),
            queue_view: Box::new(queue_view::EmptyQueue),
            saved: Box::new(saved::NothingSaved),
            threads: Box::new(threads::NoThreads),
            approvals: Box::new(approvals::NoApprovals),
            queue: Box::new(queue::Measured(measured)),
            ..Self::default().without_spaces()
        }
    }

    /// Register `registered` here, as `repo add` does.
    pub(crate) fn register(&self, registered: Registered) {
        self.recorded.registered.lock().unwrap().push(registered);
    }

    /// This stand-in on a machine whose agents start or end as `agents`
    /// says, which counts each measurement of its capacity in `measured`.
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

    /// This stand-in on a machine with no spaces.
    pub(crate) fn without_spaces(self) -> Self {
        Self {
            spaces: Box::new(spaces::NoSpaces),
            ..self
        }
    }

    /// This stand-in on a machine whose space 0 records the user's alerts
    /// in `notifications`.
    pub(crate) fn telling_user(self, notifications: &Arc<Notifications>) -> Self {
        Self {
            messages: Box::new(messages::UserAlerts(notifications.clone())),
            ..self
        }
    }

    /// This stand-in under a global config that reloads.
    pub(crate) fn reloading(self) -> Self {
        Self {
            global_config: Box::new(global_config::Reloads),
            ..self
        }
    }

    /// This stand-in on a machine that cannot continue a space handed over
    /// to it.
    pub(crate) fn continuing_none(self) -> Self {
        Self {
            packages: Box::new(packages::ContinuesNone),
            ..self
        }
    }

    /// The spaces this machine was asked to resume, in order.
    pub(crate) fn resumed(&self) -> Vec<SpaceId> {
        self.recorded.resumed.lock().unwrap().clone()
    }

    /// The spaces whose restores this machine was asked to cancel, in order.
    pub(crate) fn cancelled(&self) -> Vec<SpaceId> {
        self.recorded.cancelled.lock().unwrap().clone()
    }

    /// Fail every write of the local config of the repository `id` while
    /// `refuse` holds.
    pub(crate) fn refuse_writes(&self, id: &RepositoryId, refuse: bool) {
        let mut refusing = self.recorded.refusing.lock().unwrap();
        match refuse {
            true => refusing.insert(id.clone()),
            false => refusing.remove(id),
        };
    }

    /// Have each rerun of a CI job another machine cut off find `rerun`.
    pub(crate) fn rerun_finds(&self, rerun: CutOffRerun) {
        *self.recorded.rerun.lock().unwrap() = Some(rerun);
    }

    pub(crate) fn registered(&self) -> Vec<Registered> {
        self.recorded.registered()
    }

    /// Have the seed of `repository` stand at `progress`.
    pub(crate) fn seed_stands(&self, repository: &RepositoryId, progress: SeedProgress) {
        let mut seeds = self.recorded.seeds.lock().unwrap();
        seeds.insert(repository.clone(), progress);
    }
}

/// What the fixture records of the rest of the daemon, which its own
/// stand-ins read.
#[derive(Clone, Default)]
pub(crate) struct Recorded(Arc<State>);

#[derive(Default)]
pub(crate) struct State {
    registered: Mutex<Vec<Registered>>,
    /// The repositories whose local config a write fails to replace.
    refusing: Mutex<HashSet<RepositoryId>>,
    /// The records of the files a test keeps here, with their paths.
    kept: Vec<SentFile>,
    /// What a rerun of a CI job another machine cut off finds, none for a
    /// machine without the user's login for its forge.
    rerun: Mutex<Option<CutOffRerun>>,
    /// The spaces this machine was asked to resume.
    resumed: Mutex<Vec<SpaceId>>,
    /// The spaces whose restores this machine was asked to cancel.
    cancelled: Mutex<Vec<SpaceId>>,
    /// Where the seed of each repository stands.
    seeds: Mutex<std::collections::HashMap<RepositoryId, SeedProgress>>,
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

    /// Change the registration `id` as `change` does.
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

    fn threads(&self) -> &dyn Threads {
        &*self.threads
    }

    fn saved(&self) -> &dyn Saved {
        &*self.saved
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

    fn links(&self) -> &dyn Links {
        &*self.links
    }

    fn pooled_assignees(&self) -> &dyn PooledAssignees {
        &*self.pooled_assignees
    }

    fn granted_assignees(&self) -> &dyn GrantedAssignees {
        &*self.granted_assignees
    }
}

/// The alerts' records as the store holds them, and `Absent` for the
/// spaces'.
pub(crate) struct SuppliedRecords;

impl Records for SuppliedRecords {
    fn spaces(&self) -> &dyn SpaceRecords {
        &space_records::NoSpaceRecords
    }

    fn alerts(&self) -> &dyn AlertRecords {
        &alert_records::Stored
    }

    fn links(&self) -> &dyn LinkRecords {
        &links::NoPooledIssues
    }
}
