use shoal_store::agent_queue::EntryState;
use std::{sync::Arc, time::Duration};

use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;

use crate::daemon::{
    Manager,
    allocation::Allocation,
    scope::Caller,
    test_support::{self, agent_process, configure, manager, repository},
};
use crate::{model::Workspace, refusal::Reason, state::QueueKind, time::UnixTime};
use shoal_agents::queue::store::seeds;
use shoal_protocol::acquirers::Acquirer;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::{resources::ResourceRequest, space_names::SpaceSelector};

pub(super) struct Fixture {
    _root: tempfile::TempDir,
    pub(super) manager: Arc<Manager>,
    pub(super) workspace: Workspace,
}

impl Fixture {
    pub(super) async fn new(config: &str) -> Self {
        let (root, manager) = manager().await;
        configure(&manager, config).await;
        let checkout = repository(root.path(), "repo");
        let repo = manager
            .repositories
            .register(checkout.to_str().unwrap().into(), None, None)
            .await
            .unwrap();
        let workspace = manager
            .create_workspace(&repo.id, "worker".into(), None, None, None)
            .await
            .unwrap();
        Self {
            _root: root,
            manager,
            workspace,
        }
    }

    pub(super) fn selector(&self) -> SpaceSelector {
        SpaceSelector::id(&self.workspace.id)
    }

    pub(super) async fn agent(&self) -> (ExecutionId, Caller) {
        let execution = (self.manager.agents)
            .begin_agent_execution(&*self.manager, self.workspace.id.as_str())
            .await
            .unwrap();
        let id = execution.plan.id.clone();
        self.manager
            .agents
            .track_agent(
                &*self.manager,
                &id,
                &shoal_protocol::executions::TrackedAgent::named("claude"),
                &self.workspace.id,
                &self.workspace.name,
                false,
                Duration::ZERO,
            )
            .await;
        let caller = (self
            .manager
            .coordination
            .caller(&*self.manager, &execution.plan.scope_token))
        .await
        .unwrap()
        .unwrap();
        (id, caller)
    }

    pub(super) async fn acquire(&self, name: &str, caller: &Caller) {
        let request = ResourceRequest {
            mode: None,
            kind: None,
            pool: "lock".into(),
            name: name.into(),
            resource: None,
            reason: None,
            queue: false,
        };
        let acquired = self
            .manager
            .leases
            .acquire_resource(&*self.manager, &self.selector(), request, caller)
            .await
            .unwrap();
        assert!(
            matches!(acquired, Allocation::Granted(_)),
            "{name} not granted"
        );
    }

    pub(super) fn its_agent(&self) -> Acquirer {
        Acquirer::Agent {
            space_id: self.workspace.id.clone(),
        }
    }

    pub(super) async fn sleep(&self, execution: &ExecutionId) {
        self.sleep_since(execution, UnixTime::now()).await;
    }

    pub(super) async fn sleep_since(&self, execution: &ExecutionId, since: UnixTime) {
        let (restored, space) = (execution.clone(), self.workspace.id.clone());
        let entry = seeds::QueueEntry {
            space: Some(space),
            execution: Some(restored),
            name: "worker".into(),
            automatic: true,
            created_at: since,
            ..seeds::QueueEntry::new("restore", QueueKind::Restore, EntryState::Queued)
        };
        let queued = (self.manager.store).write(move |db| seeds::queue_entry(db, &entry));
        queued.await.unwrap();
        (self.manager.agents)
            .end_test_execution(&*self.manager, execution.clone())
            .await;
    }

    pub(super) async fn sweep(&self) {
        (self.manager.leases)
            .release_leases_of_ended_executions(&*self.manager)
            .await
            .unwrap();
    }

    pub(super) async fn permits(&self) -> Vec<(String, Acquirer)> {
        let leases = self
            .manager
            .leases
            .list_resources(&*self.manager, Some(&self.selector()))
            .await;
        let mut permits: Vec<_> = (leases.unwrap().into_iter())
            .map(|lease| (lease.name, lease.acquirer))
            .collect();
        permits.sort_by(|a, b| a.0.cmp(&b.0));
        permits
    }
}

pub(super) const POOL: &str = "[resources.lock]\ncapacity = 3\n";

pub(super) fn permit(name: &str, acquirer: &Acquirer) -> (String, Acquirer) {
    (name.to_owned(), acquirer.clone())
}

#[tokio::test]
async fn an_agents_permit_is_its_spaces_agents_and_the_users_the_users() {
    let fixture = Fixture::new(POOL).await;
    let (_, caller) = fixture.agent().await;

    fixture.acquire("agent", &caller).await;
    fixture.acquire("user", Caller::root()).await;

    let agent = fixture.its_agent();
    assert_eq!(
        fixture.permits().await,
        [permit("agent", &agent), permit("user", &Acquirer::User)]
    );
}

impl Fixture {
    pub(super) async fn lease_simulator(&self, name: &str, acquirer: Acquirer) {
        self.lease_device(name, None, acquirer).await;
    }

    async fn lease_device(&self, name: &str, udid: Option<&str>, acquirer: Acquirer) {
        let workspace = &self.workspace.id;
        test_support::lease_simulator(&self.manager, workspace, (name, udid), acquirer).await;
    }

    pub(super) async fn simulators(&self) -> Vec<String> {
        let sims = self
            .manager
            .leases
            .list_simulators(Some(&self.workspace.id));
        let mut names: Vec<_> = (sims.into_iter())
            .filter(|sim| sim.workspace_id.is_some())
            .filter_map(|sim| sim.lease_name)
            .collect();
        names.sort();
        names
    }
}

#[tokio::test]
async fn an_agents_leases_end_when_it_quits_and_the_users_stay() {
    let fixture = Fixture::new(POOL).await;
    let (execution_id, caller) = fixture.agent().await;
    fixture.acquire("agent", &caller).await;
    fixture.acquire("user", Caller::root()).await;
    fixture.lease_simulator("agent", fixture.its_agent()).await;
    fixture.lease_simulator("user", Acquirer::User).await;

    fixture
        .manager
        .agents
        .end_test_execution(&*fixture.manager, execution_id)
        .await;

    assert_eq!(fixture.permits().await, [permit("user", &Acquirer::User)]);
    assert_eq!(fixture.simulators().await, ["user"]);
}

#[tokio::test]
async fn an_asleep_agent_keeps_its_leases_until_its_restore_is_cancelled() {
    let fixture = Fixture::new(POOL).await;
    let (asleep, caller) = fixture.agent().await;
    fixture.acquire("permit", &caller).await;
    fixture.lease_simulator("sim", fixture.its_agent()).await;

    fixture.sleep(&asleep).await;
    fixture.sweep().await;
    let kept = [permit("permit", &fixture.its_agent())];
    assert_eq!(fixture.permits().await, kept);
    assert_eq!(fixture.simulators().await, ["sim"]);

    let (restored, _) = fixture.agent().await;
    let started = fixture
        .manager
        .agents
        .delete_waiting_entry("restore".into());
    started.await.unwrap();
    fixture.sweep().await;
    assert_eq!(fixture.permits().await, kept);

    fixture.sleep(&restored).await;
    let cancelled = fixture
        .manager
        .agents
        .delete_waiting_entry("restore".into());
    cancelled.await.unwrap();
    fixture.sweep().await;
    assert_eq!(fixture.permits().await, []);
    assert_eq!(fixture.simulators().await, Vec::<String>::new());
}

#[tokio::test]
async fn the_users_acquire_keeps_an_agents_permit_past_its_exit() {
    let fixture = Fixture::new(POOL).await;
    let (execution_id, caller) = fixture.agent().await;
    fixture.acquire("shared", &caller).await;

    fixture.acquire("shared", Caller::root()).await;
    fixture
        .manager
        .agents
        .end_test_execution(&*fixture.manager, execution_id)
        .await;

    assert_eq!(fixture.permits().await, [permit("shared", &Acquirer::User)]);
}

#[tokio::test]
async fn leases_of_ended_agents_are_released_and_running_ones_kept() {
    let fixture = Fixture::new(POOL).await;
    fixture.agent().await;
    let process = agent_process(&fixture.manager, &fixture.workspace.id).await;
    let demo = fixture.manager.agents.begin_execution(
        &*fixture.manager,
        fixture.workspace.id.as_str(),
        None,
        crate::daemon::executions::ExecutionKind::Command,
        Caller::root(),
    );
    let demo = demo.await.unwrap().plan.id;
    let ended = Acquirer::Agent {
        space_id: SpaceId::generate(),
    };
    let leases = [
        ("ended", ended),
        ("running", fixture.its_agent()),
        ("between-runs", Acquirer::Demo { execution_id: demo }),
    ];
    for (name, acquirer) in leases {
        fixture.lease_simulator(name, acquirer).await;
    }

    fixture.sweep().await;

    assert_eq!(fixture.simulators().await, ["between-runs", "running"]);
    process.kill();
}

impl Fixture {
    async fn simulator_demo(
        &self,
        name: &str,
        udid: &str,
        caller: &Caller,
    ) -> (ExecutionId, Caller) {
        let started = self.begin_simulator_demo(name, udid, caller).await;
        let started = started.unwrap();
        let demo = (self
            .manager
            .coordination
            .caller(&*self.manager, &started.plan.scope_token))
        .await
        .unwrap()
        .unwrap();
        (started.plan.id, demo)
    }

    async fn begin_simulator_demo(
        &self,
        name: &str,
        udid: &str,
        caller: &Caller,
    ) -> anyhow::Result<crate::daemon::executions::StartedExecution> {
        use crate::sessions::{HostName, Origin};
        use shoal_protocol::demos::{Launch, Preset, SIM_UDID};
        let launch = Launch {
            id: name.into(),
            name: name.into(),
            preset: Some(Preset::Simulator),
            open: None,
            scheme: None,
            viewer_command: None,
            environment: [(SIM_UDID.to_owned(), udid.to_owned())].into(),
            origin: Origin::created(HostName::Zmx, name.into()),
        };
        let kind = crate::daemon::executions::ExecutionKind::Command;
        let started = self.manager.agents.begin_execution_running(
            &*self.manager,
            self.workspace.id.as_str(),
            None,
            kind,
            caller,
            Some(launch),
        );
        started.await
    }

    async fn simulator_acquirers(&self) -> Vec<(String, Acquirer)> {
        let sims = self
            .manager
            .leases
            .list_simulators(Some(&self.workspace.id));
        let mut leases: Vec<_> = (sims.into_iter())
            .filter_map(|sim| Some((sim.lease_name?, sim.acquirer)))
            .collect();
        leases.sort_by(|a, b| a.0.cmp(&b.0));
        leases
    }
}

#[tokio::test]
async fn a_simulator_demo_keeps_the_lease_its_agent_took_past_the_agent() {
    let fixture = Fixture::new(POOL).await;
    let (agent, caller) = fixture.agent().await;
    fixture
        .lease_device("default", Some("DEMO"), fixture.its_agent())
        .await;
    fixture
        .lease_device("user", Some("USER"), Acquirer::User)
        .await;

    let (demo, _) = fixture.simulator_demo("app", "DEMO", &caller).await;
    fixture.simulator_demo("other", "USER", &caller).await;
    fixture
        .manager
        .agents
        .end_test_execution(&*fixture.manager, agent)
        .await;

    let demo = Acquirer::Demo { execution_id: demo };
    assert_eq!(
        fixture.simulator_acquirers().await,
        [permit("default", &demo), permit("user", &Acquirer::User)]
    );
}

#[tokio::test]
async fn a_simulator_demo_whose_lease_ended_before_it_registered_is_refused() {
    let fixture = Fixture::new(POOL).await;
    let (agent, _) = fixture.agent().await;
    fixture
        .lease_device("default", Some("DEMO"), fixture.its_agent())
        .await;
    fixture
        .manager
        .agents
        .end_test_execution(&*fixture.manager, agent)
        .await;

    let begun = fixture.begin_simulator_demo("app", "DEMO", Caller::root());
    let Err(error) = begun.await else {
        panic!("the demo registered");
    };
    let error = error.to_string();
    assert!(error.contains("lease ended"), "{error}");
    let demos = fixture.manager.demos.list(&*fixture.manager, None);
    assert!(demos.await.unwrap().is_empty());
}

#[tokio::test]
async fn a_demos_command_acquires_for_the_demo() {
    let fixture = Fixture::new(POOL).await;
    let (_, caller) = fixture.agent().await;
    fixture
        .lease_device("default", Some("DEMO"), fixture.its_agent())
        .await;
    let (demo, demo_caller) = fixture.simulator_demo("app", "DEMO", &caller).await;

    fixture.acquire("demo", &demo_caller).await;

    let demo = Acquirer::Demo { execution_id: demo };
    assert_eq!(fixture.permits().await, [permit("demo", &demo)]);
}

#[tokio::test]
async fn an_agent_ending_during_a_stop_releases_its_leases_once_the_stop_ends() {
    let fixture = Fixture::new(POOL).await;
    let (execution_id, caller) = fixture.agent().await;
    fixture.acquire("agent", &caller).await;
    let manager = &fixture.manager;
    let stopping = crate::state::WorkspaceState::Stopping;
    let reserved = (manager
        .spaces
        .reserve_lifecycle(&fixture.workspace.id, stopping))
    .await
    .unwrap();

    manager
        .agents
        .end_test_execution(&**manager, execution_id)
        .await;
    let agent = fixture.its_agent();
    assert_eq!(fixture.permits().await, [permit("agent", &agent)]);

    (manager.spaces.release_lifecycle(reserved, None))
        .await
        .unwrap();
    manager
        .leases
        .release_ended_leases_of(&**manager, &fixture.workspace.id)
        .await
        .unwrap();
    assert_eq!(fixture.permits().await, []);
}

#[tokio::test]
async fn a_release_a_busy_resource_operation_holds_off_waits_for_the_next_pass() {
    let fixture = Fixture::new(POOL).await;
    let (execution_id, caller) = fixture.agent().await;
    fixture.acquire("agent", &caller).await;
    let manager = &fixture.manager;
    let hook = crate::daemon::claims::ClaimMode::Exclusive;
    let hook = (manager.claims).space_resources([&fixture.workspace.id], hook);
    let hook = hook.await.unwrap();

    manager
        .agents
        .end_test_execution(&**manager, execution_id)
        .await;
    let agent = fixture.its_agent();
    assert_eq!(fixture.permits().await, [permit("agent", &agent)]);

    hook.release().await.unwrap();
    manager
        .leases
        .release_leases_of_ended_executions(&**manager)
        .await
        .unwrap();
    assert_eq!(fixture.permits().await, []);
    let notices = manager.notifications.list(false, 10).await.unwrap();
    assert!(
        (notices.iter()).all(|notice| notice.kind != AlertKind::ReleaseFailed),
        "no release failed"
    );
}

#[tokio::test]
async fn a_simulator_release_a_lifecycle_operation_holds_off_waits() {
    let fixture = Fixture::new(POOL).await;
    fixture.agent().await;
    fixture.lease_simulator("agent", fixture.its_agent()).await;
    let manager = &fixture.manager;
    let stopping = crate::state::WorkspaceState::Stopping;
    let _held = (manager
        .spaces
        .reserve_lifecycle(&fixture.workspace.id, stopping))
    .await
    .unwrap();

    let selector = fixture.selector();
    let released = manager
        .leases
        .release_simulator(&**manager, &selector, "agent".into())
        .await;

    let error = released.unwrap_err();
    assert_eq!(Reason::of(&error), Some(Reason::NotReady), "{error:#}");
}

#[tokio::test]
async fn releasing_an_ended_agents_leases_leaves_the_workspace_idle() {
    let fixture = Fixture::new(POOL).await;
    let (execution_id, caller) = fixture.agent().await;
    fixture.acquire("agent", &caller).await;
    fixture.lease_simulator("agent", fixture.its_agent()).await;
    let manager = &fixture.manager;
    (manager.spaces)
        .set_active_at(
            &fixture.workspace.id,
            crate::time::UnixTime::from_seconds(1),
        )
        .await
        .unwrap();

    let ended = manager.store.write(move |db| {
        shoal_store::test_support::seeds::ended_execution(db, &execution_id)?;
        Ok(())
    });
    ended.await.unwrap();
    fixture.sweep().await;

    assert_eq!(fixture.permits().await, []);
    assert_eq!(fixture.simulators().await, Vec::<String>::new());
    let active_at = manager
        .spaces
        .active_at(&fixture.workspace.id)
        .await
        .unwrap();
    assert_eq!(active_at, Some(crate::time::UnixTime::from_seconds(1)));
}
