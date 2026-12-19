use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, Result};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::{Demo, Launch, Running};
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_protocol::sessions::Origin;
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

pub(crate) const TESTED: shoal_store::Schemas = &[&crate::SCHEMA, &shoal_daemon_base::SCHEMA];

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
            typed: Mutex::default(),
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

    pub(crate) fn reserved(&self, name: &str, port: u16) {
        (self.recorded.0.ports.lock().unwrap()).insert(name.to_owned(), port);
    }

    pub(crate) fn complete(&self, execution: &ExecutionId) {
        (self.recorded.0.verifying.lock().unwrap()).insert(execution.clone());
    }

    pub(crate) fn asked_to_stop(&self) -> Vec<ExecutionId> {
        self.recorded.0.asked_to_stop.lock().unwrap().clone()
    }

    pub(crate) fn configure(&self, name: &str, demo: Demo) {
        (self.recorded.0.configured.lock().unwrap()).insert(name.to_owned(), demo);
    }

    pub(crate) fn unconfigure(&self, name: &str) {
        self.recorded.0.configured.lock().unwrap().remove(name);
    }

    pub(crate) fn grant_simulator(&self) {
        *self.recorded.0.simulator_granted.lock().unwrap() = true;
    }

    pub(crate) async fn simulator_requests(&self, count: usize) {
        let requests = || *self.recorded.0.simulator_requests.lock().unwrap();
        self.until(|| requests() >= count).await;
    }

    pub(crate) fn fail_placing(&self) {
        *self.recorded.0.placing_fails.lock().unwrap() = true;
    }

    pub(crate) fn failed_placings(&self) -> usize {
        *self.recorded.0.failed_placings.lock().unwrap()
    }

    pub(crate) async fn placements(&self, count: usize) -> Vec<Placement> {
        let placements = || self.recorded.0.placements.lock().unwrap().clone();
        self.until(|| placements().len() >= count).await;
        placements()
    }

    pub(crate) async fn stopping(&self, execution: &ExecutionId) {
        self.until(|| self.asked_to_stop().contains(execution))
            .await;
    }

    async fn until(&self, done: impl Fn() -> bool) {
        loop {
            let acted = self.recorded.0.acted.notified();
            if done() {
                return;
            }
            acted.await;
        }
    }

    pub(crate) fn show(&self, screen: &str) {
        *self.recorded.0.screen.lock().unwrap() = screen.to_owned();
    }

    pub(crate) fn typed(&self) -> Vec<(Origin, String)> {
        self.recorded.0.typed.lock().unwrap().clone()
    }

    pub(crate) async fn told(&self, count: usize) -> Vec<String> {
        let sent = || self.recorded.0.sent_up.lock().unwrap().clone();
        self.until(|| sent().len() >= count).await;
        sent()
    }
}

#[derive(Clone)]
struct Recorded(Arc<State>);

struct State {
    store: Store,
    spaces: Mutex<Vec<Space>>,
    asked_to_stop: Mutex<Vec<ExecutionId>>,
    verifying: Mutex<HashSet<ExecutionId>>,
    scope_tokens: Mutex<HashMap<ExecutionId, ScopeToken>>,
    ports: Mutex<BTreeMap<String, u16>>,
    configured: Mutex<BTreeMap<String, Demo>>,
    placements: Mutex<Vec<Placement>>,
    acted: Notify,
    screen: Mutex<String>,
    typed: Mutex<Vec<(Origin, String)>>,
    simulator_requests: Mutex<usize>,
    simulator_granted: Mutex<bool>,
    placing_fails: Mutex<bool>,
    failed_placings: Mutex<usize>,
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

const NOT_HERE: &str = "the demos' fixture has no such space";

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
