//! The service over stand-ins for the rest of the daemon, which the tests
//! of the triggers and the runner build, with one registered repository.
//! Each interface is `Absent` unless the fixture's records stand in for it.
use shoal_core::test_support::git;
use shoal_daemon_base::forge_access::ForgeAccess;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use shoal_core::config::repo::{self, ConfigLayers};
use shoal_daemon_base::{
    Absent,
    config_state::ConfigState,
    gates::Gates,
    notifications::{Coordinators, Notifications},
};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::{
    firing_ids::FiringId, queue_entry_ids::QueueEntryId, repository_ids::RepositoryId,
    space_ids::SpaceId,
};
use shoal_protocol::{
    hub::reruns::CutOffJob,
    launches::Launch,
    model::{QueuedJob, Repository, Space},
    paths::Paths,
    protocol::ItemContext,
};

use shoal_store::test_support::seeds;

use crate::{
    Runner,
    daemon::{
        Agents, Assignments, Blockers, Daemon, ExecutionRecords, Executions, Hub, JobContainers,
        Launches, Leases, Messages, Permissions, Queue, QueueRecords, Records, Repositories,
        ReviewRequests, Settings, SpaceRecords, Spaces, Stops, Usage, Workspaces,
    },
};

mod agents;
pub(crate) mod containers;
mod coordinators;
mod execution_records;
mod hub;
mod issues;
mod launches;
mod messages;
mod permissions;
mod queue;
mod queue_records;
mod repositories;
mod review_requests;
mod settings;
mod spaces;
mod usage;

/// The service over the stand-ins of the fixture's records, with one
/// registered repository.
pub(crate) struct Fixture {
    pub(crate) root: tempfile::TempDir,
    pub(crate) runner: Arc<Runner>,
    pub(crate) daemon: Arc<Supplied>,
    /// What the stand-ins record of the rest of the daemon.
    pub(crate) recorded: Recorded,
}

impl Fixture {
    /// Make the repository's checkout one whose `origin` is the forge
    /// repository at `url`.
    pub(crate) fn place_on_forge(&self, url: &str) {
        let path = &self.recorded.repository.path;
        std::fs::create_dir_all(path).unwrap();
        git(path, &["init", "-q"]);
        git(path, &["remote", "add", "origin", url]);
    }

    /// A registered repository whose local config is `local`, under a
    /// global config without triggers.
    pub(crate) async fn new(local: &str) -> Self {
        Self::supplying(local, |_| {}).await
    }

    /// [`Self::new`] over the stand-ins `supply` puts in place of the
    /// fixture's own.
    pub(crate) async fn supplying(local: &str, supply: impl FnOnce(&mut Supplied)) -> Self {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("repo");
        let repository = Repository {
            id: "repo".into(),
            number: 1.into(),
            source: path.display().to_string(),
            path,
            last_used: 1,
            name: None,
            workspaces_dir: root.path().join("workspaces"),
            contribution: false,
            shared_url: None,
        };
        let config = shoal_core::test_support::global_config("");
        let recorded = Recorded(Arc::new(State {
            repository,
            config: Arc::new(ConfigState::new(config, Default::default())),
            tracked: Mutex::new(String::new()),
            local: Mutex::new(local.to_owned()),
            contribution: AtomicBool::new(false),
            removing: AtomicBool::new(false),
            launched: Mutex::default(),
            firings: Mutex::default(),
            agents: Mutex::default(),
            messages: Mutex::default(),
            review_requests: Mutex::default(),
            new_reviewer: Mutex::default(),
            queue: Mutex::default(),
            opened: Mutex::default(),
            forgotten: Mutex::default(),
            spaces: Mutex::default(),
            spaces_fail: AtomicBool::new(false),
            could_start: AtomicBool::new(true),
            admitted: Mutex::default(),
            executions: Mutex::default(),
            handed: Mutex::default(),
            bounds: Mutex::default(),
            pooled: Mutex::new(Ok(None)),
            reports: Mutex::default(),
            queued_jobs: Mutex::default(),
            assigned: Mutex::default(),
            blocking: Mutex::default(),
            queued_issues: Mutex::default(),
        }));
        let runner = runner(&root, &recorded).await;
        let mut daemon = Supplied::recorded(&recorded, runner.notifications.clone());
        supply(&mut daemon);
        let daemon = Arc::new(daemon);
        let record = recorded.repository.clone();
        (runner.store)
            .write(move |tx| seeds::repository(tx, &record))
            .await
            .unwrap();
        Self {
            root,
            runner,
            daemon,
            recorded,
        }
    }

    /// Stop the service and start it again over the same store, as a
    /// daemon restart does, keeping the stand-ins.
    pub(crate) async fn restart(&mut self) {
        self.runner.store.shutdown().await;
        let restarted = runner(&self.root, &self.recorded).await;
        // As the daemon's startup does: a claim the stopped service dropped
        // may never have been released, since its store refuses writes.
        restarted.claims.release_earlier_runs().await.unwrap();
        let daemon =
            Arc::get_mut(&mut self.daemon).expect("no test holds the daemon across a restart");
        daemon.coordinators =
            Box::new(coordinators::Uncoordinated(restarted.notifications.clone()));
        self.runner = restarted;
    }

    pub(crate) fn configure(&self, text: &str) {
        let config = shoal_core::test_support::global_config(text);
        self.recorded.config.publish(config);
    }

    pub(crate) fn daemon(&self) -> Arc<dyn Daemon> {
        self.daemon.clone()
    }

    /// The context of a request made in the repository's checkout.
    pub(crate) fn context(&self) -> Option<ItemContext> {
        Some(ItemContext::Checkout(self.recorded.repository.id.clone()))
    }

    pub(crate) fn repository(&self) -> &RepositoryId {
        &self.recorded.repository.id
    }

    /// Record the claim `id` of `job` in a workspace of its own named
    /// `name`, whose runner launched at `launched_at` as `execution`.
    pub(crate) async fn record_claim(
        &self,
        id: &str,
        job: &QueuedJob,
        launched_at: Option<crate::time::UnixTime>,
        execution: Option<shoal_ids::execution_ids::ExecutionId>,
    ) -> crate::jobs::ClaimedJob {
        let workspace = self.record_workspace(id).await;
        let claim = crate::jobs::ClaimedJob {
            id: id.into(),
            repository_id: self.repository().clone(),
            space_id: workspace,
            execution_id: execution,
            launched_at,
            job: job.clone(),
            runner_id: None,
            taken: false,
        };
        let row = crate::jobs::claimed::records::Claim::new(
            claim.clone(),
            crate::time::UnixTime::from_seconds(0),
        );
        (self.runner.store)
            .write(move |tx| crate::jobs::claimed::records::add(tx, &row))
            .await
            .unwrap();
        claim
    }

    /// Record a workspace of the repository named `name`, as a claimed
    /// job's runs in.
    pub(crate) async fn record_workspace(&self, name: &str) -> SpaceId {
        let id = SpaceId::generate();
        let path = std::path::Path::new("/work").join(name);
        let workspace = shoal_protocol::test_support::workspace(
            id.as_str(),
            self.repository().as_str(),
            name,
            &path,
        );
        (self.runner.store)
            .write(move |tx| seeds::workspace(tx, &workspace))
            .await
            .unwrap();
        id
    }
}

/// The service over the store in `root`, reading the config `recorded`
/// holds and changing the queue rows it records.
async fn runner(root: &tempfile::TempDir, recorded: &Recorded) -> Arc<Runner> {
    let path = root.path().join("state.sqlite3");
    let store = shoal_store::test_support::unsynced_store_with(path, crate::migrations::TESTED)
        .await
        .unwrap();
    let gates = Arc::new(Gates::default());
    let forges =
        ForgeAccess::without_proxies(store.clone(), gates.clone(), recorded.config.clone());
    let signals = Arc::new(shoal_daemon_base::signals::Signals::default());
    let claims = shoal_daemon_base::claims::Claims::new(store.clone(), signals);
    Arc::new(Runner::new(
        store.clone(),
        gates,
        Default::default(),
        Arc::new(claims),
        recorded.config.clone(),
        Arc::new(Notifications::new(store)),
        Arc::new(forges),
        Arc::new(SuppliedRecords::recorded(recorded)),
        Paths::for_test(root.path()),
    ))
}

pub(crate) struct State {
    pub(crate) repository: Repository,
    config: Arc<ConfigState>,
    pub(crate) tracked: Mutex<String>,
    pub(crate) local: Mutex<String>,
    /// Whether `shoal contribute` registered the repository.
    pub(crate) contribution: AtomicBool,
    pub(crate) removing: AtomicBool,
    /// What each launch asked for, with the space it opened, oldest first.
    pub(crate) launched: Mutex<Vec<(SpaceId, Launch)>>,
    /// The space the launch from each firing opened.
    pub(crate) firings: Mutex<HashMap<FiringId, SpaceId>>,
    /// The spaces whose agent runs or waits.
    pub(crate) agents: Mutex<HashSet<SpaceId>>,
    /// Each message sent to a space's agent, with that space, oldest first.
    pub(crate) messages: Mutex<Vec<(SpaceId, String)>>,
    /// Each review request, with the reviewer that took it, oldest first.
    pub(crate) review_requests: Mutex<Vec<(SpaceId, Launch)>>,
    /// The reviewer that takes every review request, as one that replaced
    /// a reviewer someone influenced.
    pub(crate) new_reviewer: Mutex<Option<SpaceId>>,
    /// The agent queue's entries that wait or start.
    pub(crate) queue: Mutex<HashSet<QueueEntryId>>,
    /// The space each queued launch opened, once it did.
    pub(crate) opened: Mutex<HashMap<QueueEntryId, SpaceId>>,
    /// The repositories whose job entries left the queue, in order.
    pub(crate) forgotten: Mutex<Vec<RepositoryId>>,
    pub(crate) spaces: Mutex<Vec<Space>>,
    /// Whether reading the spaces fails.
    pub(crate) spaces_fail: AtomicBool,
    /// Whether a job could start beside those in use.
    pub(crate) could_start: AtomicBool,
    pub(crate) admitted: Mutex<Vec<(QueueEntryId, RepositoryId, QueuedJob)>>,
    pub(crate) executions: Mutex<crate::daemon::RecordedExecutions>,
    /// The CI jobs cut off that the hub keeps, none for a machine in no
    /// hub.
    pub(crate) handed: Mutex<Option<Vec<CutOffJob>>>,
    /// The lower bounds of stopped jobs told to the hub.
    pub(crate) bounds: Mutex<Vec<shoal_protocol::hub::pool::JobLowerBound>>,
    /// What the hub answers a report of waiting jobs with: the spaces
    /// this machine drops, none in no hub, or an error.
    pub(crate) pooled: Mutex<Result<Option<Vec<SpaceId>>, String>>,
    /// The reports of waiting jobs sent to the hub.
    pub(crate) reports: Mutex<Vec<shoal_protocol::hub::pool::JobReport>>,
    /// The handles of the waiting jobs a poll queued here, in order.
    pub(crate) queued_jobs: Mutex<Vec<String>>,
    /// The issues spaces not done link as assigned.
    pub(crate) assigned: Mutex<HashSet<ItemRef>>,
    /// The issues spaces' blockers name, with those spaces.
    pub(crate) blocking: Mutex<HashMap<ItemRef, Vec<SpaceId>>>,
    /// The issues queued launches start on.
    pub(crate) queued_issues: Mutex<HashSet<ItemRef>>,
}

impl State {
    pub(crate) fn tasks(&self) -> Vec<Vec<String>> {
        let launched = self.launched.lock().unwrap();
        launched
            .iter()
            .map(|(_, launch)| launch.task.clone())
            .collect()
    }

    pub(crate) fn opened_spaces(&self) -> Vec<SpaceId> {
        let launched = self.launched.lock().unwrap();
        launched.iter().map(|(space, _)| space.clone()).collect()
    }

    pub(crate) fn run_agent(&self, id: &SpaceId) {
        self.agents.lock().unwrap().insert(id.clone());
    }

    pub(crate) fn stop_agent(&self, id: &SpaceId) {
        self.agents.lock().unwrap().remove(id);
    }

    fn layers(&self) -> Result<ConfigLayers> {
        let tracked = self.tracked.lock().unwrap().clone();
        let local = self.local.lock().unwrap().clone();
        Ok(ConfigLayers {
            worktree_file: repo::parse(&tracked)?,
            local_config: repo::parse(&local)?,
            ..Default::default()
        })
    }
}

/// What the fixture records of the rest of the daemon, which its own
/// stand-ins read.
#[derive(Clone)]
pub(crate) struct Recorded(Arc<State>);

impl std::ops::Deref for Recorded {
    type Target = State;

    fn deref(&self) -> &State {
        &self.0
    }
}

/// One stand-in per interface the triggers and the runner take of the rest
/// of the daemon.
pub(crate) struct Supplied {
    repositories: Box<dyn Repositories>,
    settings: Box<dyn Settings>,
    queue: Box<dyn Queue>,
    agents: Box<dyn Agents>,
    messages: Box<dyn Messages>,
    launches: Arc<dyn Launches>,
    review_requests: Arc<dyn ReviewRequests>,
    permissions: Box<dyn Permissions>,
    spaces: Box<dyn Spaces>,
    assignments: Box<dyn Assignments>,
    blockers: Box<dyn Blockers>,
    pub(crate) usage: Box<dyn Usage>,
    executions: Box<dyn Executions>,
    stops: Box<dyn Stops>,
    workspaces: Box<dyn Workspaces>,
    leases: Box<dyn Leases>,
    pub(crate) job_containers: Box<dyn JobContainers>,
    hub: Box<dyn Hub>,
    coordinators: Box<dyn Coordinators>,
}

impl Supplied {
    /// The fixture's records for the repository, its settings, the agent
    /// queue, the agents, their messages, launches and review requests, the
    /// spaces, their issues and the hub; the user as every caller; space 0,
    /// whose alerts are `notifications`, as every space's coordinator; no
    /// container runtime; and `Absent` for the rest.
    fn recorded(recorded: &Recorded, notifications: Arc<Notifications>) -> Self {
        Self {
            repositories: Box::new(recorded.clone()),
            settings: Box::new(recorded.clone()),
            queue: Box::new(recorded.clone()),
            agents: Box::new(recorded.clone()),
            messages: Box::new(recorded.clone()),
            launches: Arc::new(recorded.clone()),
            review_requests: Arc::new(recorded.clone()),
            permissions: Box::new(permissions::User),
            spaces: Box::new(recorded.clone()),
            assignments: Box::new(recorded.clone()),
            blockers: Box::new(recorded.clone()),
            usage: Box::new(Absent),
            executions: Box::new(Absent),
            stops: Box::new(Absent),
            workspaces: Box::new(Absent),
            leases: Box::new(Absent),
            job_containers: Box::new(containers::NoRuntime),
            hub: Box::new(recorded.clone()),
            coordinators: Box::new(coordinators::Uncoordinated(notifications)),
        }
    }
}

/// Supply usage samples of no workspace.
pub(crate) fn unsampled(daemon: &mut Supplied) {
    daemon.usage = Box::new(usage::Unsampled);
}

impl Daemon for Supplied {
    fn repositories(&self) -> &dyn Repositories {
        &*self.repositories
    }

    fn settings(&self) -> &dyn Settings {
        &*self.settings
    }

    fn queue(&self) -> &dyn Queue {
        &*self.queue
    }

    fn agents(&self) -> &dyn Agents {
        &*self.agents
    }

    fn messages(&self) -> &dyn Messages {
        &*self.messages
    }

    fn launches(self: Arc<Self>) -> Arc<dyn Launches> {
        self.launches.clone()
    }

    fn review_requests(self: Arc<Self>) -> Arc<dyn ReviewRequests> {
        self.review_requests.clone()
    }

    fn permissions(&self) -> &dyn Permissions {
        &*self.permissions
    }

    fn spaces(&self) -> &dyn Spaces {
        &*self.spaces
    }

    fn assignments(&self) -> &dyn Assignments {
        &*self.assignments
    }

    fn blockers(&self) -> &dyn Blockers {
        &*self.blockers
    }

    fn usage(&self) -> &dyn Usage {
        &*self.usage
    }

    fn executions(&self) -> &dyn Executions {
        &*self.executions
    }

    fn stops(&self) -> &dyn Stops {
        &*self.stops
    }

    fn workspaces(&self) -> &dyn Workspaces {
        &*self.workspaces
    }

    fn leases(&self) -> &dyn Leases {
        &*self.leases
    }

    fn job_containers(&self) -> &dyn JobContainers {
        &*self.job_containers
    }

    fn hub(&self) -> &dyn Hub {
        &*self.hub
    }

    fn coordinators(&self) -> &dyn Coordinators {
        &*self.coordinators
    }
}

/// One stand-in per subsystem whose records the runner reads and writes.
struct SuppliedRecords {
    queue: Box<dyn QueueRecords>,
    executions: Box<dyn ExecutionRecords>,
    spaces: Box<dyn SpaceRecords>,
}

impl SuppliedRecords {
    /// The fixture's records of the agent queue's rows, the executions and
    /// the jobs' spaces.
    fn recorded(recorded: &Recorded) -> Self {
        Self {
            queue: Box::new(recorded.clone()),
            executions: Box::new(recorded.clone()),
            spaces: Box::new(recorded.clone()),
        }
    }
}

impl Records for SuppliedRecords {
    fn queue(&self) -> &dyn QueueRecords {
        &*self.queue
    }

    fn executions(&self) -> &dyn ExecutionRecords {
        &*self.executions
    }

    fn spaces(&self) -> &dyn SpaceRecords {
        &*self.spaces
    }
}

/// A directory holding an executable `program`, as the runner finds a
/// forge's runner program on its `PATH`.
pub(crate) fn runner_program(root: &std::path::Path, program: &str) -> std::ffi::OsString {
    use std::os::unix::fs::PermissionsExt as _;
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let path = bin.join(program);
    std::fs::write(&path, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin.into_os_string()
}
