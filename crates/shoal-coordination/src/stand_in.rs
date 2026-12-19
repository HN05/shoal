//! The service over stand-ins for the rest of the daemon, which
//! coordination's tests build. Each interface is `Absent` unless the
//! fixture's records stand in for it or a test supplies it.
use shoal_daemon_base::operations::Operations;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use futures_util::future::BoxFuture;
use shoal_daemon_base::{
    Absent,
    alerts::Sent,
    config_state::ConfigState,
    gates::Gates,
    notifications::{Coordinators, Notifications, Source},
    signals::Signals,
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{Space, Workspace};
use shoal_protocol::paths::Paths;
use shoal_protocol::reviews::ReviewId;
use shoal_store::Store;
use shoal_store::test_support::seeds;

use crate::{
    Coordination,
    alerts::NewAlert,
    config::repo::RepoConfig,
    daemon::{
        Agents, AlertRecords, Callers, Daemon, Files, Gate, Holds, Hub, Links, Merges, Messages,
        Queue, Records, Relay, Repositories, ReviewRecords, Settings, SpaceRecords, Spaces,
        TurnRecords,
    },
};

mod agents;
mod alert_records;
pub(crate) mod callers;
pub(crate) mod gate;
pub(crate) mod hub;
mod messages;
mod queue;
mod repositories;
mod review_records;
mod settings;
mod space_records;
mod spaces;
pub(crate) mod turns;

/// The service over the stand-ins a test supplies.
pub(crate) struct Fixture {
    pub(crate) root: tempfile::TempDir,
    pub(crate) coordination: Arc<Coordination>,
    pub(crate) daemon: Arc<Supplied>,
    pub(crate) notifications: Arc<Notifications>,
    recorded: Recorded,
}

impl Fixture {
    pub(crate) async fn new() -> Self {
        Self::supplying(|_| {}).await
    }

    /// The service over the stand-ins `supply` puts in place of the
    /// fixture's own.
    pub(crate) async fn supplying(supply: impl FnOnce(&mut Supplied)) -> Self {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::for_test(std::fs::canonicalize(root.path()).unwrap());
        std::fs::create_dir_all(&paths.state).unwrap();
        let store = shoal_store::test_support::unsynced_store_with(
            paths.state.join("state.db"),
            crate::migrations::TESTED,
        )
        .await
        .unwrap();
        let notifications = Arc::new(Notifications::new(store.clone()));
        let config = Arc::new(ConfigState::new(
            shoal_core::test_support::global_config(""),
            Default::default(),
        ));
        let recorded = Recorded(Arc::new(State {
            store: store.clone(),
            config: config.clone(),
            spaces: Mutex::default(),
            elsewhere: Mutex::default(),
            agents: Mutex::default(),
            local: Mutex::default(),
            agreements: Mutex::default(),
        }));
        let mut daemon = Supplied::recorded(&recorded);
        supply(&mut daemon);
        let daemon = Arc::new(daemon);
        let records: Arc<dyn Records> = daemon.clone();
        let gates = Arc::new(Gates::default());
        let signals = Arc::new(Signals::default());
        let claims = shoal_daemon_base::claims::Claims::new(store.clone(), signals.clone());
        let coordination = Arc::new(Coordination::new(
            store.clone(),
            gates.clone(),
            Arc::new(claims),
            config,
            notifications.clone(),
            signals,
            Arc::new(Operations::new(paths, gates, store, Default::default())),
            records,
        ));
        let _ = daemon.coordination.set(coordination.clone());
        Self {
            root,
            coordination,
            daemon,
            notifications,
            recorded,
        }
    }

    /// The service on a machine in no hub, over the stand-ins `supply` puts
    /// in place of the fixture's own.
    pub(crate) async fn in_no_hub(supply: impl FnOnce(&mut Supplied)) -> Self {
        Self::supplying(|daemon| {
            daemon.hub = Box::new(hub::Alone);
            supply(daemon);
        })
        .await
    }

    /// Record a ready workspace `name` of the fixture's repository, below
    /// `parent` when it names one.
    pub(crate) async fn workspace(&self, name: &str, parent: Option<&SpaceId>) -> Workspace {
        self.workspace_in("repo", name, parent, None).await
    }

    /// Register the repository `id`.
    pub(crate) async fn repository(&self, id: &str) -> RepositoryId {
        let path = std::path::Path::new("/").join(id);
        let registered = shoal_protocol::test_support::repository(id, &path);
        let id = registered.id.clone();
        self.store()
            .write(move |tx| seeds::repository(tx, &registered))
            .await
            .unwrap();
        id
    }

    /// Give the repository `id` the local config `toml`, which the
    /// settings of its spaces take over the global config.
    pub(crate) fn set_local_config(&self, id: &RepositoryId, toml: &str) {
        let config = toml::from_str(toml).unwrap();
        (self.recorded.0.local.lock().unwrap()).insert(id.clone(), config);
    }

    /// Record a ready workspace `name` of `repository` in `mode`, below
    /// `parent` when it names one.
    pub(crate) async fn workspace_in(
        &self,
        repository: &str,
        name: &str,
        parent: Option<&SpaceId>,
        mode: Option<&str>,
    ) -> Workspace {
        let repository = self.repository(repository).await;
        let path = self.root.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        let mut workspace =
            shoal_protocol::test_support::workspace(name, repository.as_str(), name, &path);
        workspace.mode = mode.map(|mode| mode.parse().unwrap());
        let (recorded, parent) = (workspace.clone(), parent.cloned());
        workspace.number = self
            .store()
            .write(move |tx| {
                let number = seeds::workspace(tx, &recorded)?;
                if let Some(parent) = parent {
                    seeds::parent(tx, &recorded.id, &parent)?;
                }
                Ok(number)
            })
            .await
            .unwrap();
        let space = shoal_protocol::test_support::space(&workspace);
        self.recorded.0.spaces.lock().unwrap().push(space);
        workspace
    }

    /// Publish `text` as the global config.
    pub(crate) fn configure(&self, text: &str) {
        let config = shoal_core::test_support::global_config(text);
        self.recorded.0.config.publish(config);
    }

    /// The store the service and the stand-ins share.
    pub(crate) fn store(&self) -> &Store {
        &self.recorded.0.store
    }

    /// Record a chat `name` in `mode`, of `repository` when it names one,
    /// below `parent` when it names one.
    pub(crate) async fn chat(
        &self,
        name: &str,
        mode: &str,
        repository: Option<&RepositoryId>,
        parent: Option<&SpaceId>,
    ) -> Space {
        let path = self.root.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        let mut chat: Space = serde_json::from_value(serde_json::json!({
            "id": name,
            "name": name,
            "repository_id": repository,
            "mode": mode,
            "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
            "workdir": {"kind": "checkout", "path": path},
            "started_at": 0,
        }))
        .unwrap();
        let (recorded, parent) = (chat.clone(), parent.cloned());
        chat.number = self
            .store()
            .write(move |tx| {
                let number = seeds::chat(tx, &recorded)?;
                if let Some(parent) = parent {
                    seeds::parent(tx, &recorded.id, &parent)?;
                }
                Ok(number)
            })
            .await
            .unwrap();
        self.recorded.0.spaces.lock().unwrap().push(chat.clone());
        chat
    }

    /// Record `assignments` as the `--permission` given to the agent of the
    /// space `id`.
    pub(crate) fn give(&self, id: &SpaceId, assignments: &[&str]) {
        let assignments: Vec<String> = assignments.iter().map(|a| (*a).to_owned()).collect();
        let narrowing = crate::config::permissions::PermissionsConfig::assigned(&assignments);
        let mut spaces = self.recorded.0.spaces.lock().unwrap();
        let space = spaces.iter_mut().find(|space| space.id == *id).unwrap();
        space.narrowing = narrowing.unwrap();
    }

    /// Record that the space `reader` reads the worktree at `path` that the
    /// space `writer` writes, which may be gone.
    pub(crate) fn reads(&self, reader: &SpaceId, writer: &SpaceId, path: &std::path::Path) {
        let read: shoal_protocol::model::WorktreeAccess =
            serde_json::from_value(serde_json::json!({
                "worktree": {"id": writer, "number": 1, "path": path},
                "access": "read",
                "writers": [{"id": writer, "number": 99, "name": writer}],
            }))
            .unwrap();
        let mut spaces = self.recorded.0.spaces.lock().unwrap();
        let space = spaces.iter_mut().find(|space| space.id == *reader).unwrap();
        space.accesses.push(read);
    }

    /// Record that the space `id` has `access` to the worktree `worktree`,
    /// holding it when `hold`.
    pub(crate) fn accesses(
        &self,
        id: &SpaceId,
        worktree: &shoal_ids::worktree_ids::WorktreeId,
        (access, hold): (shoal_protocol::model::Access, bool),
    ) {
        let given: shoal_protocol::model::WorktreeAccess =
            serde_json::from_value(serde_json::json!({
                "worktree": {"id": worktree, "number": 1, "path": "/worktree"},
                "access": access,
                "hold": hold,
            }))
            .unwrap();
        let mut spaces = self.recorded.0.spaces.lock().unwrap();
        let space = spaces.iter_mut().find(|space| space.id == *id).unwrap();
        space.accesses.push(given);
    }

    /// The reviews whose reviewer agreed to settle a finding, in order.
    pub(crate) fn agreements(&self) -> Vec<ReviewId> {
        self.recorded.0.agreements.lock().unwrap().clone()
    }

    /// The space `id`, as the daemon reads it.
    pub(crate) fn space_of(&self, id: &SpaceId) -> Space {
        self.recorded.find(id).unwrap()
    }

    /// Forget the space `id`, as a removal that keeps no removal record
    /// does, with what coordination keeps of it.
    pub(crate) async fn forget(&self, id: &SpaceId) {
        (self.recorded.0.spaces.lock().unwrap()).retain(|space| space.id != *id);
        let id = id.clone();
        (self.store())
            .write(move |tx| {
                shoal_store::test_support::seeds::forget_space(tx, &id)?;
                crate::threads::forget_space(tx, &id)
            })
            .await
            .unwrap();
    }

    /// Have the machine `machine` of the hub run the space `id`.
    pub(crate) fn run_elsewhere(&self, id: &SpaceId, machine: &str) {
        let mut elsewhere = self.recorded.0.elsewhere.lock().unwrap();
        elsewhere.insert(id.clone(), machine.to_owned());
    }

    /// Say that the agent of the space `id` runs.
    pub(crate) fn run_agent(&self, id: &SpaceId) {
        self.recorded.0.agents.lock().unwrap().insert(id.clone());
    }

    /// The messages of the unread alerts queued for the agents of the
    /// space `id`, oldest first.
    pub(crate) async fn queued(&self, id: &SpaceId) -> Vec<String> {
        let id = id.clone();
        let state = self.store().state();
        let kept = shoal_daemon_base::alerts::of_recipient(&state, Some(&id)).into_iter();
        let unread = kept.filter(|kept| !kept.read);
        unread.map(|kept| kept.message().to_owned()).collect()
    }
}

impl std::ops::Deref for Fixture {
    type Target = Supplied;

    /// The daemon of stand-ins, which the service's operations take.
    fn deref(&self) -> &Supplied {
        &self.daemon
    }
}

/// What the fixture records of the rest of the daemon, which its own
/// stand-ins read.
#[derive(Clone)]
pub(crate) struct Recorded(Arc<State>);

struct State {
    store: Store,
    /// The global config, which the service shares.
    config: Arc<ConfigState>,
    spaces: Mutex<Vec<Space>>,
    /// The spaces another machine runs, each with that machine.
    elsewhere: Mutex<HashMap<SpaceId, String>>,
    /// The spaces whose agent runs.
    agents: Mutex<HashSet<SpaceId>>,
    /// Each repository's local config.
    local: Mutex<HashMap<RepositoryId, RepoConfig>>,
    /// The reviews whose reviewer agreed to settle a finding, in order.
    agreements: Mutex<Vec<ReviewId>>,
}

impl Recorded {
    fn find(&self, id: &SpaceId) -> Option<Space> {
        let spaces = self.0.spaces.lock().unwrap();
        spaces.iter().find(|space| space.id == *id).cloned()
    }
}

/// One stand-in per interface coordination takes of the rest of the
/// daemon and of its records.
pub(crate) struct Supplied {
    pub(crate) spaces: Box<dyn Spaces>,
    pub(crate) holds: Box<dyn Holds>,
    pub(crate) merges: Box<dyn Merges>,
    pub(crate) files: Box<dyn Files>,
    pub(crate) agents: Box<dyn Agents>,
    pub(crate) messages: Box<dyn Messages>,
    pub(crate) queue: Box<dyn Queue>,
    pub(crate) callers: Box<dyn Callers>,
    pub(crate) hub: Box<dyn Hub>,
    pub(crate) relay: Box<dyn Relay>,
    pub(crate) repositories: Box<dyn Repositories>,
    pub(crate) settings: Box<dyn Settings>,
    pub(crate) gate: Box<dyn Gate>,
    pub(crate) links: Box<dyn Links>,
    pub(crate) space_records: Box<dyn SpaceRecords>,
    pub(crate) review_records: Box<dyn ReviewRecords>,
    pub(crate) turn_records: Box<dyn TurnRecords>,
    pub(crate) alert_records: Box<dyn AlertRecords>,
    /// The service, which routes the alerts that the base's notifications
    /// pass to a coordinator, as the daemon does.
    coordination: OnceLock<Arc<Coordination>>,
}

impl Supplied {
    /// The fixture's records for the spaces, the repositories, the agents,
    /// their alerts, the reviewers' agreements and the settings, an empty
    /// agent queue, and `Absent` for the rest.
    fn recorded(recorded: &Recorded) -> Self {
        Self {
            spaces: Box::new(recorded.clone()),
            holds: Box::new(Absent),
            merges: Box::new(Absent),
            files: Box::new(Absent),
            agents: Box::new(recorded.clone()),
            messages: Box::new(recorded.clone()),
            queue: Box::new(recorded.clone()),
            callers: Box::new(Absent),
            hub: Box::new(Absent),
            relay: Box::new(Absent),
            repositories: Box::new(recorded.clone()),
            settings: Box::new(recorded.clone()),
            gate: Box::new(Absent),
            links: Box::new(Absent),
            space_records: Box::new(recorded.clone()),
            review_records: Box::new(recorded.clone()),
            turn_records: Box::new(Absent),
            alert_records: Box::new(recorded.clone()),
            coordination: OnceLock::new(),
        }
    }
}

impl Daemon for Supplied {
    fn spaces(&self) -> &dyn Spaces {
        &*self.spaces
    }

    fn holds(&self) -> &dyn Holds {
        &*self.holds
    }

    fn merges(&self) -> &dyn Merges {
        &*self.merges
    }

    fn files(&self) -> &dyn Files {
        &*self.files
    }

    fn agents(&self) -> &dyn Agents {
        &*self.agents
    }

    fn messages(&self) -> &dyn Messages {
        &*self.messages
    }

    fn queue(&self) -> &dyn Queue {
        &*self.queue
    }

    fn callers(&self) -> &dyn Callers {
        &*self.callers
    }

    fn hub(&self) -> &dyn Hub {
        &*self.hub
    }

    fn relay(&self) -> &dyn Relay {
        &*self.relay
    }

    fn repositories(&self) -> &dyn Repositories {
        &*self.repositories
    }

    fn settings(&self) -> &dyn Settings {
        &*self.settings
    }

    fn gate(&self) -> &dyn Gate {
        &*self.gate
    }

    fn links(&self) -> &dyn Links {
        &*self.links
    }

    fn coordinators(&self) -> &dyn Coordinators {
        self
    }
}

impl Coordinators for Supplied {
    fn tell<'a>(
        &'a self,
        alert: NewAlert,
        for_user: bool,
        source: Source,
    ) -> BoxFuture<'a, anyhow::Result<Sent>> {
        let coordination = self.coordination.get().cloned();
        Box::pin(async move {
            let coordination = coordination.expect("the fixture supplies its coordination");
            coordination
                .send_up_alert(self, alert, for_user, source)
                .await
        })
    }
}

impl Records for Supplied {
    fn spaces(&self) -> &dyn SpaceRecords {
        &*self.space_records
    }

    fn reviews(&self) -> &dyn ReviewRecords {
        &*self.review_records
    }

    fn turns(&self) -> &dyn TurnRecords {
        &*self.turn_records
    }

    fn alerts(&self) -> &dyn AlertRecords {
        &*self.alert_records
    }
}
