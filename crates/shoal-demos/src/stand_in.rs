//! The service over stand-ins for the rest of the daemon, which the tests
//! of demos build. It does not stop or inspect executions, so tests of
//! those live in `shoal-daemon`.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, Result};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::{Demo, Launch, Running};
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_store::Store;
use shoal_store::test_support::seeds;
use tokio::sync::Notify;

use crate::{
    Demos,
    daemon::{
        Alerts, Daemon, Executions, Hosts, Placement, Ports, Settings, Simulators, Spaces, Stops,
    },
    model::{Space, Workspace},
    paths::{Paths, StateFiles as _},
    records,
};

mod alerts;
mod executions;
mod hosts;
mod ports;
mod settings;
mod simulators;
mod spaces;
mod stops;

/// The schemas beside core that the stores of the subsystem's tests keep.
pub(crate) const TESTED: shoal_store::Schemas = &[&crate::SCHEMA, &shoal_daemon_base::SCHEMA];

/// The service over the stand-ins of the fixture's records.
pub(crate) struct Fixture {
    pub(crate) root: tempfile::TempDir,
    pub(crate) demos: Arc<Demos>,
    pub(crate) daemon: Arc<Supplied>,
    pub(crate) paths: Paths,
    recorded: Recorded,
}

impl Fixture {
    pub(crate) async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::for_test(std::fs::canonicalize(root.path()).unwrap());
        std::fs::create_dir_all(&paths.state).unwrap();
        let store = shoal_store::test_support::unsynced_store_with(paths.database(), TESTED)
            .await
            .unwrap();
        let recorded = Recorded(Arc::new(State {
            store: store.clone(),
            spaces: Mutex::default(),
            asked_to_stop: Mutex::default(),
            verifying: Mutex::default(),
            scope_tokens: Mutex::default(),
            ports: Mutex::default(),
            configured: Mutex::default(),
            placements: Mutex::default(),
            acted: Notify::new(),
            screen: Mutex::default(),
            placing_fails: Mutex::default(),
            simulator_requests: Mutex::default(),
            simulator_granted: Mutex::default(),
            failed_placings: Mutex::default(),
            sent_up: Mutex::default(),
        }));
        Self {
            root,
            demos: Arc::new(Demos::new(
                store,
                (paths.clone(), Default::default()),
                Arc::default(),
                Default::default(),
            )),
            daemon: Arc::new(Supplied::recorded(&recorded)),
            paths,
            recorded,
        }
    }

    /// Record a ready workspace `name` with its directory under the root.
    /// Put the space `id` below the system space, as the machine's own work.
    pub(crate) fn below_system(&self, id: &SpaceId) {
        let mut spaces = self.recorded.0.spaces.lock().unwrap();
        let space = spaces.iter_mut().find(|space| space.id == *id).unwrap();
        space.parent = Some(shoal_protocol::model::SpaceRef {
            id: SpaceId::system(),
            name: "system".into(),
            worktree: None,
        });
    }

    pub(crate) async fn workspace(&self, name: &str) -> Workspace {
        let path = self.root.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        let mut workspace = shoal_protocol::test_support::workspace(name, "repo", name, &path);
        let recorded = workspace.clone();
        workspace.number = (self.demos.store)
            .write(move |tx| {
                let repository = shoal_protocol::test_support::repository("repo", "/repo".as_ref());
                seeds::repository(tx, &repository)?;
                seeds::workspace(tx, &recorded)
            })
            .await
            .unwrap();
        let space = shoal_protocol::test_support::space(&workspace);
        self.recorded.0.spaces.lock().unwrap().push(space);
        workspace
    }

    /// Record `launch` as a demo of `workspace`, run by an execution of its
    /// own, as listings show it.
    pub(crate) async fn demo(&self, workspace: &SpaceId, launch: Launch) -> Running {
        let execution = ExecutionId::generate();
        (self.recorded.0.scope_tokens.lock().unwrap())
            .insert(execution.clone(), ScopeToken::generate());
        let (space, recorded) = (workspace.clone(), execution.clone());
        (self.demos.store)
            .write(move |tx| {
                let run =
                    shoal_protocol::test_support::execution(recorded.as_str(), space.as_str());
                seeds::execution(tx, &run)?;
                records::record(tx, &recorded, &space, &launch)
            })
            .await
            .unwrap();
        let listed = self.demos.list(&*self.daemon, None).await.unwrap();
        (listed.into_iter())
            .find(|demo| demo.execution_id == execution)
            .expect("the demo runs")
    }

    /// Reserve `port` under `name`, as a port the test holds.
    pub(crate) fn reserved(&self, name: &str, port: u16) {
        (self.recorded.0.ports.lock().unwrap()).insert(name.to_owned(), port);
    }

    /// Say that `execution` verifies its end, as its wrapper's end does.
    pub(crate) fn complete(&self, execution: &ExecutionId) {
        (self.recorded.0.verifying.lock().unwrap()).insert(execution.clone());
    }

    /// The executions asked to stop, whose wrappers all listen.
    pub(crate) fn asked_to_stop(&self) -> Vec<ExecutionId> {
        self.recorded.0.asked_to_stop.lock().unwrap().clone()
    }

    /// Configure the demo `name` as `demo`.
    pub(crate) fn configure(&self, name: &str, demo: Demo) {
        (self.recorded.0.configured.lock().unwrap()).insert(name.to_owned(), demo);
    }

    /// Configure no demo `name`.
    pub(crate) fn unconfigure(&self, name: &str) {
        self.recorded.0.configured.lock().unwrap().remove(name);
    }

    /// Grant the simulator from now on.
    pub(crate) fn grant_simulator(&self) {
        *self.recorded.0.simulator_granted.lock().unwrap() = true;
    }

    /// Wait until the daemon has asked for a simulator `count` times.
    pub(crate) async fn simulator_requests(&self, count: usize) {
        let requests = || *self.recorded.0.simulator_requests.lock().unwrap();
        self.until(|| requests() >= count).await;
    }

    /// Make starting the worker that places a demo fail.
    pub(crate) fn fail_placing(&self) {
        *self.recorded.0.placing_fails.lock().unwrap() = true;
    }

    /// How many times starting that worker failed.
    pub(crate) fn failed_placings(&self) -> usize {
        *self.recorded.0.failed_placings.lock().unwrap()
    }

    /// Wait until the daemon has asked to place `count` demos, and return
    /// them.
    pub(crate) async fn placements(&self, count: usize) -> Vec<Placement> {
        let placements = || self.recorded.0.placements.lock().unwrap().clone();
        self.until(|| placements().len() >= count).await;
        placements()
    }

    /// Wait until the daemon has asked `execution` to stop.
    pub(crate) async fn stopping(&self, execution: &ExecutionId) {
        self.until(|| self.asked_to_stop().contains(execution))
            .await;
    }

    /// Wait until `done` holds, checking whenever the daemon asks to place
    /// a demo or stop one, or sends a message up.
    async fn until(&self, done: impl Fn() -> bool) {
        loop {
            let acted = self.recorded.0.acted.notified();
            if done() {
                return;
            }
            acted.await;
        }
    }

    /// Make every demo's place show `screen`.
    pub(crate) fn show(&self, screen: &str) {
        *self.recorded.0.screen.lock().unwrap() = screen.to_owned();
    }

    /// Wait until `count` messages were sent up, and return them.
    pub(crate) async fn told(&self, count: usize) -> Vec<String> {
        let sent = || self.recorded.0.sent_up.lock().unwrap().clone();
        self.until(|| sent().len() >= count).await;
        sent()
    }
}

/// What the fixture records of the rest of the daemon, which its own
/// stand-ins read.
#[derive(Clone)]
struct Recorded(Arc<State>);

struct State {
    /// The store the executions' records are in.
    store: Store,
    spaces: Mutex<Vec<Space>>,
    /// The executions asked to stop.
    asked_to_stop: Mutex<Vec<ExecutionId>>,
    /// The executions a test says verify their end, whatever their record
    /// holds.
    verifying: Mutex<HashSet<ExecutionId>>,
    /// The scope token each demo's execution acts with.
    scope_tokens: Mutex<HashMap<ExecutionId, ScopeToken>>,
    /// The ports reserved, by name.
    ports: Mutex<BTreeMap<String, u16>>,
    /// The demos configured, by name.
    configured: Mutex<BTreeMap<String, Demo>>,
    /// The demos asked to be placed.
    placements: Mutex<Vec<Placement>>,
    /// Notified once a demo is asked to be placed or to stop, or a message is
    /// sent up.
    acted: Notify,
    /// What every demo's place shows.
    screen: Mutex<String>,
    /// How many times the daemon asked for a simulator.
    simulator_requests: Mutex<usize>,
    /// Whether the simulator is granted, else busy.
    simulator_granted: Mutex<bool>,
    /// Whether starting the worker that places a demo fails.
    placing_fails: Mutex<bool>,
    /// How many times starting that worker failed.
    failed_placings: Mutex<usize>,
    /// The messages sent up.
    sent_up: Mutex<Vec<String>>,
}

impl Recorded {
    fn find(&self, id: &SpaceId) -> Option<Space> {
        let spaces = self.0.spaces.lock().unwrap();
        spaces.iter().find(|space| space.id == *id).cloned()
    }

    fn workspace(&self, id: &SpaceId) -> Result<Workspace> {
        let space = self.find(id).with_context(|| format!("{NOT_HERE}: {id}"))?;
        (space.into_workspace()).map_err(|_| anyhow::anyhow!("{NOT_HERE}: chat {id}"))
    }
}

/// What a test reached that the fixture did not record.
const NOT_HERE: &str = "the demos' fixture has no such space";

/// One stand-in per interface demos take of the rest of the daemon.
pub(crate) struct Supplied {
    spaces: Box<dyn Spaces>,
    executions: Box<dyn Executions>,
    stops: Box<dyn Stops>,
    ports: Box<dyn Ports>,
    settings: Box<dyn Settings>,
    simulators: Box<dyn Simulators>,
    alerts: Box<dyn Alerts>,
    hosts: Box<dyn Hosts>,
}

impl Supplied {
    /// The fixture's records for every interface.
    fn recorded(recorded: &Recorded) -> Self {
        Self {
            spaces: Box::new(recorded.clone()),
            executions: Box::new(recorded.clone()),
            stops: Box::new(recorded.clone()),
            ports: Box::new(recorded.clone()),
            settings: Box::new(recorded.clone()),
            simulators: Box::new(recorded.clone()),
            alerts: Box::new(recorded.clone()),
            hosts: Box::new(recorded.clone()),
        }
    }
}

impl Daemon for Supplied {
    fn spaces(&self) -> &dyn Spaces {
        &*self.spaces
    }

    fn executions(&self) -> &dyn Executions {
        &*self.executions
    }

    fn stops(&self) -> &dyn Stops {
        &*self.stops
    }

    fn ports(&self) -> &dyn Ports {
        &*self.ports
    }

    fn settings(&self) -> &dyn Settings {
        &*self.settings
    }

    fn simulators(&self) -> &dyn Simulators {
        &*self.simulators
    }

    fn alerts(&self) -> &dyn Alerts {
        &*self.alerts
    }

    fn hosts(&self) -> &dyn Hosts {
        &*self.hosts
    }
}
