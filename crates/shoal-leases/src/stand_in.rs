use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use shoal_daemon_base::{
    Absent, config_state::ConfigState, gates::Gates, notifications::Coordinators,
    notifications::Notifications,
};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::acquirers::Acquirer;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::approvals::ApprovalRequest;
use shoal_protocol::priority::Priority;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::test_support::seeds;

use crate::{
    Leases,
    config::repo::ConfigLayers,
    daemon::{
        AgentRecords, Agents, ApprovalRecords, Approvals, Daemon, Demos, Hooks, Messages, Queue,
        Records, Repositories, RepositoryRecords, Settings, SpaceRecords, Spaces,
    },
    hooks::HookKind,
    model::Workspace,
    time::UnixTime,
};

mod agents;
mod approval_records;
mod approvals;
mod coordinators;
mod demos;
mod hooks;
mod messages;
mod queue;
mod settings;
mod space_records;
mod spaces;

pub(crate) use approval_records::Requests;
pub(crate) use hooks::StandInHook;

pub(crate) struct Fixture {
    _root: tempfile::TempDir,
    pub(crate) leases: Leases,
    pub(crate) daemon: Supplied,
    pub(crate) recorded: Recorded,
    pub(crate) records: Arc<Requests>,
    pub(crate) workspace: Workspace,
}

impl Fixture {
    pub(crate) async fn new(global: &str, repo: &str) -> Self {
        Self::supplying(global, repo, |_| {}).await
    }

    pub(crate) async fn supplying(
        global: &str,
        repo: &str,
        supply: impl FnOnce(&mut Supplied),
    ) -> Self {
        let root = tempfile::tempdir().unwrap();
        let store = shoal_store::test_support::unsynced_store_with(
            root.path().join("state.db"),
            crate::migrations::TESTED,
        )
        .await
        .unwrap();
        let workspace = workspace(root.path().join("worktree"));
        record(&store, &workspace).await;
        let config = Arc::new(ConfigState::new(
            shoal_core::test_support::global_config(global),
            Default::default(),
        ));
        let notifications = Arc::new(Notifications::new(store.clone()));
        let requests = Arc::new(Requests::default());
        let asleep = Arc::new(Mutex::default());
        let records = Arc::new(SuppliedRecords {
            approvals: requests.clone(),
            asleep: asleep.clone(),
        });
        let gates = Arc::new(Gates::default());
        let signals = Arc::new(shoal_daemon_base::signals::Signals::default());
        let claims = shoal_daemon_base::claims::Claims::new(store.clone(), signals);
        let leases = Leases::new(
            store,
            gates,
            Arc::new(claims),
            config,
            notifications.clone(),
            records,
            shoal_core::host_readings::HostReadings::fixed(),
        );
        let recorded = Recorded(Arc::new(State {
            workspace: workspace.clone(),
            layers: Mutex::new(layers(repo)),
            hooks: Mutex::default(),
            hooks_run: Mutex::default(),
            agents: Mutex::default(),
            executions: Mutex::default(),
            spaces: Mutex::default(),
            asleep,
            ranking: Mutex::default(),
            told: Mutex::default(),
            touched: Mutex::default(),
            announced: Mutex::default(),
        }));
        Self {
            _root: root,
            leases,
            daemon: {
                let mut daemon = Supplied::recorded(&recorded, notifications);
                supply(&mut daemon);
                daemon
            },
            recorded,
            records: requests,
            workspace,
        }
    }

    pub(crate) fn configure(&self, repo: &str) {
        *self.recorded.layers.lock().unwrap() = layers(repo);
    }

    pub(crate) fn sleep(&self, id: &SpaceId, since: UnixTime) {
        if *id != self.workspace.id {
            self.recorded.spaces.lock().unwrap().insert(id.clone());
        }
        self.recorded
            .asleep
            .lock()
            .unwrap()
            .insert(id.clone(), since);
    }

    pub(crate) fn rank(&self, ranking: &[(&SpaceId, Priority)]) {
        let ranking = ranking
            .iter()
            .map(|(id, priority)| ((*id).clone(), *priority));
        *self.recorded.ranking.lock().unwrap() = ranking.collect();
    }

    pub(crate) fn selector(&self) -> SpaceSelector {
        SpaceSelector::id(&self.workspace.id)
    }

    pub(crate) async fn lease_simulator(&self, name: &str, acquirer: Acquirer) {
        let leased = shoal_protocol::sim::SimulatorState::Leased;
        self.record_simulator(name, acquirer, leased).await;
    }

    pub(crate) async fn record_simulator(
        &self,
        name: &str,
        acquirer: Acquirer,
        state: shoal_protocol::sim::SimulatorState,
    ) {
        let sim = shoal_protocol::sim::Simulator {
            id: name.into(),
            udid: None,
            device: "phone".into(),
            runtime: "ios".into(),
            workspace_id: Some(self.workspace.id.clone()),
            last_workspace_id: None,
            lease_name: Some(name.into()),
            reason: None,
            state,
            last_used: crate::time::UnixTime::now(),
            error: None,
            installed_apps: None,
            acquirer,
        };
        self.leases.record_simulator(&sim).await.unwrap();
    }

    pub(crate) async fn simulators(&self) -> Vec<String> {
        let sims = self.leases.list_simulators(Some(&self.workspace.id));
        let mut names: Vec<_> = (sims.into_iter())
            .filter(|sim| sim.workspace_id.is_some())
            .filter_map(|sim| sim.lease_name)
            .collect();
        names.sort();
        names
    }

    pub(crate) async fn notified(&self) -> Vec<(AlertKind, String)> {
        let listed = self.leases.notifications.list(false, 100).await.unwrap();
        (listed.into_iter())
            .map(|notification| (notification.kind, notification.message))
            .collect()
    }
}

fn layers(repo: &str) -> ConfigLayers {
    ConfigLayers {
        worktree_file: crate::config::repo::parse(repo).unwrap(),
        ..ConfigLayers::default()
    }
}

fn workspace(path: PathBuf) -> Workspace {
    serde_json::from_value(serde_json::json!({
        "id": "workspace",
        "number": 1,
        "name": "worker",
        "repository_id": "repo",
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
        "started_at": 0, "worktree_id": "workspace", "workdir": {
            "kind": "worktree",
            "id": "workspace", "branch": "worker",
            "path": path,
        },
        "path": path,
        "branch": "worker",
        "state": "ready",
        "checkout": {"state": "created", "base": {"commit": "abc"}, "git_dir": "/admin"},
        "error": null,
        "base_commit": null,
        "base_ref": null,
        "git_dir": null,
    }))
    .unwrap()
}

async fn record(store: &shoal_store::Store, workspace: &Workspace) {
    let recorded = workspace.clone();
    store
        .write(move |tx| {
            let repository = shoal_protocol::test_support::repository("repo", "/repo".as_ref());
            seeds::repository(tx, &repository)?;
            seeds::workspace(tx, &recorded)?;
            Ok(())
        })
        .await
        .unwrap();
}

#[derive(Clone)]
pub(crate) struct Recorded(Arc<State>);

pub(crate) struct State {
    workspace: Workspace,
    layers: Mutex<ConfigLayers>,
    pub(crate) hooks: Mutex<HashMap<HookKind, StandInHook>>,
    pub(crate) hooks_run: Mutex<Vec<PathBuf>>,
    pub(crate) agents: Mutex<HashSet<SpaceId>>,
    pub(crate) executions: Mutex<HashSet<ExecutionId>>,
    spaces: Mutex<HashSet<SpaceId>>,
    pub(crate) asleep: Arc<Mutex<HashMap<SpaceId, UnixTime>>>,
    ranking: Mutex<Vec<(SpaceId, Priority)>>,
    pub(crate) told: Mutex<Vec<(SpaceId, String)>>,
    pub(crate) touched: Mutex<Vec<SpaceId>>,
    pub(crate) announced: Mutex<Vec<ApprovalRequest>>,
}

impl std::ops::Deref for Recorded {
    type Target = State;

    fn deref(&self) -> &State {
        &self.0
    }
}

pub(crate) struct Supplied {
    spaces: Box<dyn Spaces>,
    hooks: Box<dyn Hooks>,
    settings: Box<dyn Settings>,
    repositories: Box<dyn Repositories>,
    agents: Box<dyn Agents>,
    queue: Box<dyn Queue>,
    pub(crate) demos: Box<dyn Demos>,
    messages: Box<dyn Messages>,
    approvals: Box<dyn Approvals>,
    coordinators: Box<dyn Coordinators>,
}

impl Supplied {
    fn recorded(recorded: &Recorded, notifications: Arc<Notifications>) -> Self {
        Self {
            spaces: Box::new(recorded.clone()),
            hooks: Box::new(recorded.clone()),
            settings: Box::new(recorded.clone()),
            repositories: Box::new(Absent),
            agents: Box::new(recorded.clone()),
            queue: Box::new(recorded.clone()),
            demos: Box::new(Absent),
            messages: Box::new(recorded.clone()),
            approvals: Box::new(recorded.clone()),
            coordinators: Box::new(coordinators::Uncoordinated(notifications)),
        }
    }
}

pub(crate) fn no_demos(daemon: &mut Supplied) {
    daemon.demos = Box::new(demos::NoDemos);
}

impl Daemon for Supplied {
    fn spaces(&self) -> &dyn Spaces {
        &*self.spaces
    }

    fn hooks(&self) -> &dyn Hooks {
        &*self.hooks
    }

    fn settings(&self) -> &dyn Settings {
        &*self.settings
    }

    fn repositories(&self) -> &dyn Repositories {
        &*self.repositories
    }

    fn agents(&self) -> &dyn Agents {
        &*self.agents
    }

    fn queue(&self) -> &dyn Queue {
        &*self.queue
    }

    fn demos(&self) -> &dyn Demos {
        &*self.demos
    }

    fn messages(&self) -> &dyn Messages {
        &*self.messages
    }

    fn approvals(&self) -> &dyn Approvals {
        &*self.approvals
    }

    fn coordinators(&self) -> &dyn Coordinators {
        &*self.coordinators
    }
}

struct SuppliedRecords {
    approvals: Arc<Requests>,
    /// The agents asleep, which [`Fixture::sleep`] records.
    asleep: Arc<Mutex<HashMap<SpaceId, UnixTime>>>,
}

impl Records for SuppliedRecords {
    fn agents(&self) -> &dyn AgentRecords {
        self
    }

    fn approvals(&self) -> &dyn ApprovalRecords {
        &*self.approvals
    }

    fn repositories(&self) -> &dyn RepositoryRecords {
        &Absent
    }

    fn spaces(&self) -> &dyn SpaceRecords {
        &space_records::OneWorkspace
    }
}

impl AgentRecords for SuppliedRecords {
    fn asleep_since(
        &self,
        _: &shoal_store::State,
        space: &SpaceId,
    ) -> anyhow::Result<Option<UnixTime>> {
        Ok(self.asleep.lock().unwrap().get(space).copied())
    }
}
