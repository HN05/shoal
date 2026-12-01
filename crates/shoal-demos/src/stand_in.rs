//! The service over stand-ins for the rest of the daemon, which the tests
//! of demos build. It does not stop or inspect executions, so tests of
//! those live in `shoal-daemon`.
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, Result};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::{Launch, Running};
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_store::Store;
use shoal_store::test_support::seeds;

use crate::{
    Demos,
    daemon::{Daemon, Executions, Ports, Spaces, Stops},
    model::{Space, Workspace},
    paths::{Paths, StateFiles as _},
    records,
};

mod executions;
mod ports;
mod spaces;
mod stops;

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
        let store = shoal_store::test_support::unsynced_store(paths.database())
            .await
            .unwrap();
        let recorded = Recorded(Arc::new(State {
            store: store.clone(),
            spaces: Mutex::default(),
            completing: Mutex::default(),
            asked_to_stop: Mutex::default(),
            ports: Mutex::default(),
        }));
        Self {
            root,
            demos: Arc::new(Demos::new(store, paths.clone())),
            daemon: Arc::new(Supplied::recorded(&recorded)),
            paths,
            recorded,
        }
    }

    /// Record a ready workspace `name` with its directory under the root.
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
        let (space, recorded) = (workspace.clone(), execution.clone());
        (self.demos.store)
            .write(move |tx| {
                let run =
                    shoal_protocol::test_support::execution(recorded.as_str(), space.as_str());
                seeds::execution(tx, &run, Some(&ScopeToken::generate()))?;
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

    /// Say that `execution` is completing, as its wrapper's end does.
    pub(crate) fn complete(&self, execution: &ExecutionId) {
        (self.recorded.0.completing.lock().unwrap()).insert(execution.clone());
    }

    /// The executions asked to stop, whose wrappers all listen.
    pub(crate) fn asked_to_stop(&self) -> Vec<ExecutionId> {
        self.recorded.0.asked_to_stop.lock().unwrap().clone()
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
    /// The executions a test says are completing.
    completing: Mutex<HashSet<ExecutionId>>,
    /// The executions asked to stop.
    asked_to_stop: Mutex<Vec<ExecutionId>>,
    /// The ports reserved, by name.
    ports: Mutex<BTreeMap<String, u16>>,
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
}

impl Supplied {
    /// The fixture's records for every interface.
    fn recorded(recorded: &Recorded) -> Self {
        Self {
            spaces: Box::new(recorded.clone()),
            executions: Box::new(recorded.clone()),
            stops: Box::new(recorded.clone()),
            ports: Box::new(recorded.clone()),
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
}
