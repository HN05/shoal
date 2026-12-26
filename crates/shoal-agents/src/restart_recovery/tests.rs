//! Startup reconciles the unknown executions of stopped agents from their
//! recovery records and the processes they left.
use shoal_core::test_support::stalls::guard;
use shoal_store::test_support::seeds;
use std::fs;

use super::*;
use crate::model::Workspace;
use crate::process::identity::{Identity, IdentityExt};
use crate::stand_in::Fixture;
use crate::state::AgentState;
use shoal_protocol::sessions::{HostName, Origin};
use shoal_protocol::space_names::SpaceSelector;

/// The service over the stand-in with a workspace, holding the lock the
/// tests that read the whole process table share. Another test's
/// terminating process may have an unreadable environment before it
/// disappears, so they take turns through a file lock, which tests in
/// other processes see too; .config/nextest.toml groups them.
struct Locked {
    fixture: Fixture,
    workspace: Workspace,
    _lock: fs::File,
}

async fn locked() -> Locked {
    let lock = tokio::task::spawn_blocking(|| {
        let path = std::env::temp_dir().join("shoal-overload-tests.lock");
        let file = (fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true))
        .open(path)
        .unwrap();
        file.lock().unwrap();
        file
    });
    let lock = lock.await.unwrap();
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("load").await;
    Locked {
        fixture,
        workspace,
        _lock: lock,
    }
}

/// A process whose identity stays verifiable until it is killed.
fn sleeper() -> (tokio::process::Child, Identity) {
    let child = tokio::process::Command::new("sleep")
        .arg("60")
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let identity = process::capture(child.id().unwrap()).unwrap().unwrap();
    (child, identity)
}

async fn exited() -> Identity {
    let (mut child, identity) = sleeper();
    child.kill().await.unwrap();
    child.wait().await.unwrap();
    identity
}

/// Record an execution of the agent `fixture` as a restart leaves it, with the
/// stop's handoff saved.
async fn interrupted(
    locked: &Locked,
    id: &str,
    wrapper: &Identity,
    child: Option<&Identity>,
    stage: Option<Stage>,
) {
    let (id, workspace_id) = (ExecutionId::from(id), locked.workspace.id.clone());
    let (wrapper, child) = (wrapper.clone(), child.cloned());
    let group = child.as_ref().map(|child| child.pid);
    let saved = (id.clone(), workspace_id.clone());
    (locked.fixture.agents.store)
        .write(move |db| {
            let mut recorded =
                shoal_protocol::test_support::execution(id.as_str(), workspace_id.as_str());
            recorded.state = ExecutionState::Unknown;
            (recorded.wrapper, recorded.child, recorded.group_id) = (Some(wrapper), child, group);
            recorded.agent = Some("fixture".into());
            seeds::execution(db, &recorded)
        })
        .await
        .unwrap();
    let (id, workspace_id) = saved;
    let saved = serde_json::json!({
        "agent": "fixture",
        "cause": {"kind": "pressure", "load": "memory"},
        "stage": stage,
        "mode": "worker",
    });
    (locked.fixture.agents)
        .seed_saved_json(
            &*locked.fixture.daemon,
            &workspace_id,
            &id,
            &saved.to_string(),
        )
        .await
        .unwrap();
}

/// Record an execution whose wrapper never started its command: unknown,
/// with no child and no recovery record.
async fn unstarted(locked: &Locked, id: &str, wrapper: &Identity) {
    interrupted(locked, id, wrapper, None, None).await;
    forgotten(locked, &[id]).await;
}

/// Forget what the executions `ids` saved.
async fn forgotten(locked: &Locked, ids: &[&str]) {
    let ids: Vec<ExecutionId> = ids.iter().map(|id| (*id).into()).collect();
    (locked
        .fixture
        .agents
        .forget_saved_for_test(&*locked.fixture.daemon, &ids))
    .await
    .unwrap();
}

/// `identity` as a process born just before the one now at its PID.
fn born_earlier(identity: &Identity) -> Identity {
    let (start, tick) = identity.birth.rsplit_once(':').unwrap();
    let tick: u64 = tick.parse().unwrap();
    Identity {
        birth: format!("{start}:{}", tick - 1),
        ..identity.clone()
    }
}

/// The executions the store records for the workspace, by ID.
async fn kept(locked: &Locked) -> Vec<String> {
    let executions = locked.fixture.agents.space_executions(&locked.workspace.id);
    (executions.await.unwrap().into_iter())
        .map(|execution| execution.id.into())
        .collect()
}

/// The recovery record of the execution `id`.
async fn record(locked: &Locked, id: &str) -> Option<Record> {
    locked.fixture.agents.saved_record(&id.into()).await
}

/// The executions whose restore the workspace's stopped agents ask the
/// agent queue for.
async fn requested(locked: &Locked) -> Vec<String> {
    let requests = locked
        .fixture
        .agents
        .restore_requests_of(&locked.workspace.id);
    (requests.await.into_iter())
        .map(|(id, _)| id.into())
        .collect()
}

/// The messages of the alerts that a recovery is blocked.
fn blocked(fixture: &Fixture) -> Vec<String> {
    let notified = fixture.recorded.notified.lock().unwrap();
    (notified.iter())
        .filter(|(kind, _)| *kind == AlertKind::RecoveryBlocked)
        .map(|(_, message)| message.clone())
        .collect()
}

/// Reconcile once, as startup does.
async fn reconcile_once(fixture: &Fixture) -> Pending {
    (fixture
        .agents
        .reconcile_interrupted_agents(&*fixture.daemon))
    .await
    .unwrap()
}

/// Restarting the machine ended every process of an earlier boot, though
/// their recorded process group IDs may name processes of this one. Its
/// agents did not choose to stop: each is saved for the agent queue to
/// restore, as a shutdown's stop saves it, the one a stop left half done
/// too.
#[tokio::test]
async fn reconciliation_forgets_executions_of_an_earlier_boot_keeping_what_they_saved() {
    use crate::execution::recovery::LastSession;
    let locked = locked().await;
    let workspace = &locked.workspace;
    let (_alive, live) = sleeper();
    let earlier = live.recorded_in("an-earlier-boot");
    let stopping = Some(Stage::Stopping);
    interrupted(&locked, "rebooted", &earlier, Some(&earlier), stopping).await;
    interrupted(&locked, "unrecorded", &earlier, None, None).await;
    // Without a session to resume, it needs `shoal resume` to pick one.
    interrupted(&locked, "sessionless", &earlier, None, None).await;
    // A pass interrupted after keeping its session, which is gone.
    interrupted(&locked, "kept", &earlier, None, None).await;
    let kept_session = LastSession {
        narrowing: Default::default(),
        mode: "worker".into(),
        model: Default::default(),
        turn: None,
        execution: "kept".into(),
        agent: "fixture".into(),
        session: Some("kept-session".into()),
        moved: false,
        copied: None,
        converted: false,
        handoff: None,
        origin: None,
        stop: None,
    };
    forgotten(&locked, &["unrecorded", "sessionless", "kept"]).await;
    let agents = &locked.fixture.agents;
    (agents.save_last_session(&*locked.fixture.daemon, &workspace.id, kept_session.clone()))
        .await
        .unwrap();
    let unrecorded = ExecutionId::from("unrecorded");
    (agents.seed_reported_session(
        &*locked.fixture.daemon,
        &workspace.id,
        &unrecorded,
        "rebooted-session",
    ))
    .await
    .unwrap();
    let rebooted = ExecutionId::from("rebooted");
    (agents.seed_reported_session(
        &*locked.fixture.daemon,
        &workspace.id,
        &rebooted,
        "half-stopped",
    ))
    .await
    .unwrap();
    // The reboot ended its agent mid-turn, which its last session keeps.
    let selector = SpaceSelector::id(&workspace.id);
    let fixture = &locked.fixture;
    let working = AgentState::Working;
    (fixture.agents)
        .set_agent_state(&*fixture.daemon, &selector, working, Some(unrecorded), None)
        .await
        .unwrap();
    let Locked {
        fixture,
        workspace,
        _lock,
    } = locked;
    let locked = Locked {
        fixture: fixture.restart().await,
        workspace,
        _lock,
    };
    reconcile_once(&locked.fixture).await;
    assert!(kept(&locked).await.is_empty());
    let rebooted = record(&locked, "rebooted").await.unwrap();
    assert_eq!(
        rebooted.cause,
        Some(shoal_protocol::agent_ends::EndCause::Pressure {
            load: shoal_protocol::agent_ends::Load::Memory,
            reading: None,
        })
    );
    // The one that saved nothing is saved as stopped mid-turn, with its session.
    let unrecorded = record(&locked, "unrecorded").await.unwrap();
    assert_eq!(unrecorded.stage, Some(Stage::Stopped));
    assert_eq!(unrecorded.turn, Some(AgentState::Working));
    assert_eq!(unrecorded.session, Some("rebooted-session".into()));
    assert_eq!(requested(&locked).await, ["rebooted", "unrecorded"]);
    assert!(record(&locked, "sessionless").await.is_some());
    let last = locked
        .fixture
        .agents
        .saved_last_session(&"kept".into())
        .await;
    assert_eq!(last, Some(kept_session));
    assert!(blocked(&locked.fixture).is_empty());
    let read = locked.fixture.recorded.exits_read.lock().unwrap().clone();
    assert!(
        read.contains(&locked.workspace.id),
        "usage reads the ended agents: {read:?}"
    );
}

/// Record an execution of an earlier boot, run by `wrapper`, whose agent ran
/// in `origin`, without a recovery record.
async fn ended_in_place(locked: &Locked, id: &str, wrapper: &Identity, origin: &Origin) {
    let (id, space) = (id.to_owned(), locked.workspace.id.clone());
    let (wrapper, origin) = (wrapper.clone(), origin.clone());
    (locked.fixture.agents.store)
        .write(move |db| {
            let mut recorded = shoal_protocol::test_support::execution(&id, space.as_str());
            recorded.state = ExecutionState::Unknown;
            recorded.wrapper = Some(wrapper);
            (recorded.origin, recorded.agent) = (Some(origin), Some("fixture".into()));
            seeds::execution(db, &recorded)
        })
        .await
        .unwrap();
}

/// An earlier boot's agent is saved in its terminal host's place, whether it
/// saved no record or one without that place.
#[tokio::test]
async fn an_earlier_boots_agent_keeps_its_place() {
    let locked = locked().await;
    let workspace = &locked.workspace;
    let (_alive, live) = sleeper();
    let earlier = live.recorded_in("an-earlier-boot");
    let origin = Origin::created(HostName::Zmx, "shared".into());
    ended_in_place(&locked, "placed", &earlier, &origin).await;
    ended_in_place(&locked, "stopping", &earlier, &origin).await;
    let stopping = serde_json::json!({"agent": "fixture", "stage": "stopping", "mode": "worker"});
    (locked.fixture.agents)
        .seed_saved_json(
            &*locked.fixture.daemon,
            &workspace.id,
            &"stopping".into(),
            &stopping.to_string(),
        )
        .await
        .unwrap();

    reconcile_once(&locked.fixture).await;

    assert_eq!(
        record(&locked, "placed").await.unwrap().origin,
        Some(origin.clone())
    );
    assert_eq!(
        record(&locked, "stopping").await.unwrap().origin,
        Some(origin)
    );
}

/// A protection stop whose wrapper saved its record but ended with its boot
/// before the restore was queued is saved for the agent queue.
#[tokio::test]
async fn an_earlier_boots_agent_its_wrapper_waited_to_restore_is_requested() {
    let locked = locked().await;
    let workspace = &locked.workspace;
    let (_alive, live) = sleeper();
    let earlier = live.recorded_in("an-earlier-boot");
    interrupted(&locked, "waited", &earlier, None, Some(Stage::Stopped)).await;
    let waited = serde_json::json!({
        "agent": "fixture",
        "stage": "stopped",
        "mode": "worker",
        "waiting": earlier,
    });
    let agents = &locked.fixture.agents;
    (agents.seed_saved_json(
        &*locked.fixture.daemon,
        &workspace.id,
        &"waited".into(),
        &waited.to_string(),
    ))
    .await
    .unwrap();
    (agents.seed_reported_session(
        &*locked.fixture.daemon,
        &workspace.id,
        &"waited".into(),
        "session",
    ))
    .await
    .unwrap();

    reconcile_once(&locked.fixture).await;

    assert_eq!(requested(&locked).await, ["waited"]);
}

/// The unknown execution `waited` of a protection stop whose wrapper of
/// this boot saved its agent, with a session to resume, and then exited
/// unreported, after a daemon restart or a lost connection.
async fn waited_for_by_an_exited_wrapper(locked: &Locked) {
    let workspace = &locked.workspace;
    let wrapper = exited().await;
    interrupted(locked, "waited", &wrapper, None, Some(Stage::Stopped)).await;
    let waited = serde_json::json!({
        "agent": "fixture",
        "stage": "stopped",
        "mode": "worker",
        "waiting": wrapper,
    });
    let (agents, daemon) = (&locked.fixture.agents, &*locked.fixture.daemon);
    (agents.seed_saved_json(daemon, &workspace.id, &"waited".into(), &waited.to_string()))
        .await
        .unwrap();
    (agents.seed_reported_session(daemon, &workspace.id, &"waited".into(), "session"))
        .await
        .unwrap();
}

/// A wrapper that exited before it queued the restore it waited to carry
/// out leaves the restore to the agent queue.
#[tokio::test]
async fn an_agent_whose_waiting_wrapper_exited_before_queueing_its_restore_is_requested() {
    let locked = locked().await;
    waited_for_by_an_exited_wrapper(&locked).await;

    let pending = reconcile_once(&locked.fixture).await;

    assert!(pending.waiting.is_empty() && !pending.unresolved);
    assert!(kept(&locked).await.is_empty());
    assert_eq!(requested(&locked).await, ["waited"]);
}

/// A wrapper that exited once it queued the restore leaves that entry,
/// which the agent queue's pass adopts, so the agent restores once.
#[tokio::test]
async fn an_agent_whose_waiting_wrapper_queued_its_restore_keeps_that_entry() {
    let locked = locked().await;
    waited_for_by_an_exited_wrapper(&locked).await;
    let space = (locked.fixture.daemon.spaces())
        .space(&SpaceSelector::id(&locked.workspace.id))
        .await
        .unwrap();
    let restore = crate::queue::store::WaitingRestore {
        space,
        execution: "waited".into(),
        agent: "fixture".into(),
    };
    (locked.fixture.agents.store)
        .write(move |tx| crate::queue::store::record_waiting_restore(tx, &restore).map(drop))
        .await
        .unwrap();

    reconcile_once(&locked.fixture).await;

    assert!(kept(&locked).await.is_empty());
    assert!(requested(&locked).await.is_empty());
}

#[tokio::test]
async fn reconciliation_forgets_an_unstarted_execution_whose_wrapper_exited() {
    let locked = locked().await;
    let wrapper = exited().await;
    unstarted(&locked, "unstarted", &wrapper).await;
    // A process group shows that its command started, though its child
    // exited before its identity was read. The group is one the test led
    // and ended, so no process of the host holds it.
    unstarted(&locked, "started", &wrapper).await;
    let group = exited().await.pid;
    (locked.fixture.agents.store)
        .write(move |db| {
            crate::executions::records::update(db, &"started".into(), |record| {
                record.group_id = Some(group)
            });
            Ok(())
        })
        .await
        .unwrap();
    let workspace = &locked.workspace.id;
    (locked.fixture.agents)
        .seed_reported_session(
            &*locked.fixture.daemon,
            workspace,
            &"started".into(),
            "session",
        )
        .await
        .unwrap();
    let pending = reconcile_once(&locked.fixture).await;
    assert!(pending.waiting.is_empty() && !pending.unresolved);
    assert!(kept(&locked).await.is_empty());
    // The one that started its command saved nothing, so its agent is
    // saved as its wrapper ended unreported; the other started none. Its
    // user may have quit it, so it waits for `shoal resume` even with a
    // session to resume.
    assert!(requested(&locked).await.is_empty());
    let started = record(&locked, "started").await.unwrap();
    assert_eq!(started.stage, Some(Stage::Stopped));
    assert_eq!(
        started.cause,
        Some(shoal_protocol::agent_ends::EndCause::Unreported)
    );
    assert!(record(&locked, "unstarted").await.is_none());
    assert!(blocked(&locked.fixture).is_empty());
}

#[tokio::test]
async fn reconciliation_forgets_an_unstarted_execution_whose_wrapper_pid_was_reused() {
    let locked = locked().await;
    let (_later, live) = sleeper();
    unstarted(&locked, "reused", &born_earlier(&live)).await;
    let pending = reconcile_once(&locked.fixture).await;
    assert!(pending.waiting.is_empty() && !pending.unresolved);
    assert!(kept(&locked).await.is_empty());
}

#[tokio::test]
async fn reconciliation_keeps_an_unstarted_execution_while_its_wrapper_runs() {
    let locked = locked().await;
    let (_alive, wrapper) = sleeper();
    unstarted(&locked, "alive", &wrapper).await;
    let pending = reconcile_once(&locked.fixture).await;
    assert_eq!(pending.waiting.len(), 1);
    let executions = locked.fixture.agents.space_executions(&locked.workspace.id);
    let executions = executions.await.unwrap();
    let [execution] = executions.as_slice() else {
        panic!("{executions:?}");
    };
    assert_eq!(execution.state, ExecutionState::Unknown);
}

#[tokio::test]
async fn unresolved_stopped_agents_are_reconciled_once_their_survivors_exit() {
    let locked = Arc::new(locked().await);
    let wrapper = exited().await;
    let (mut survivor, child) = sleeper();
    let stopped = Some(Stage::Stopped);
    interrupted(&locked, "survivor", &wrapper, Some(&child), stopped).await;
    let reconciling = tokio::spawn({
        let locked = locked.clone();
        async move {
            let fixture = &locked.fixture;
            reconcile(&fixture.agents, &*fixture.daemon, Duration::from_millis(50)).await
        }
    });
    let store = &locked.fixture.agents.store;
    let mut changed = shoal_store::test_support::watches::Commits::new(store);
    let notified = async {
        while blocked(&locked.fixture).is_empty() {
            tokio::task::yield_now().await;
        }
    };
    guard("the survivor's report", notified).await;
    assert_eq!(kept(&locked).await.len(), 1);
    survivor.kill().await.unwrap();
    survivor.wait().await.unwrap();
    let forgotten = async {
        while !kept(&locked).await.is_empty() {
            changed.next().await;
        }
    };
    guard("the execution's forgetting", forgotten).await;
    assert!(record(&locked, "survivor").await.is_some());
    reconciling.abort();
}

#[tokio::test]
async fn forgetting_an_unknown_agent_settles_and_reports_its_exit_once() {
    let f = Fixture::new().await;
    let space = f.chat("unknown").await;
    let records = f.agents.records.clone();
    let inherited = f.agents.config.inherited().clone();
    let failures = f.agents.restarts.failures.clone();
    f.agents
        .store
        .write(move |tx| {
            let records = (&*records, &inherited, &failures);
            let id = ExecutionId::from("unknown");
            crate::executions::lifecycle::mark_unknown(tx, &id)?;
            let expected = FollowUps::settle(&space).and(FollowUps::call(Call::RecordExit(space)));
            assert_eq!(
                forget_unknown_execution(tx, records, &id)?,
                (true, expected)
            );
            assert_eq!(
                forget_unknown_execution(tx, records, &id)?,
                (false, FollowUps::default())
            );
            Ok(())
        })
        .await
        .unwrap();
}
