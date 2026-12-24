use shoal_core::test_support::stalls::guard;
use shoal_store::agent_queue::EntryState;
use std::{collections::HashSet, sync::atomic::Ordering, time::Duration};

use shoal_ids::space_ids::SpaceId;

use shoal_protocol::{
    hub::{
        packages::{Handed, Handing},
        placement::Decision,
    },
    model::{Space, Workspace},
    placement::{Policy, Reason, snapshot::Lifetime},
    space_names::SpaceSelector,
};

use crate::queue::store::seeds;
use crate::state::QueueKind;
use crate::{stand_in::Fixture, state::AgentState};

/// A fixture under `keep_awake = "handover"` on a machine joined to a hub,
/// with a workspace whose agent works and one whose agent is idle.
async fn handing_over() -> (Fixture, Workspace, Workspace) {
    let fixture = Fixture::with_config("[machine]\nkeep_awake = 'handover'\n").await;
    fixture.recorded.hands_over.store(true, Ordering::SeqCst);
    let (working, idle) = (
        fixture.workspace("working").await,
        fixture.workspace("idle").await,
    );
    for (workspace, state) in [(&working, AgentState::Working), (&idle, AgentState::Idle)] {
        let space = SpaceSelector::id(&workspace.id);
        (fixture.agents)
            .set_agent_state(&*fixture.daemon, &space, state, None, None)
            .await
            .unwrap();
    }
    (fixture, working, idle)
}

/// The hub's word that `workspace` went to another machine.
fn went(workspace: &Workspace) -> (Space, Handed) {
    let decision = Decision {
        machine: "desktop".into(),
        name: "desktop".into(),
        reason: Reason::Caller {
            lifetime: Lifetime::Lasting,
        },
        policy: Policy::Balanced,
        unanswered: None,
        skipped: Vec::new(),
        agent: None,
    };
    let destination = shoal_protocol::hub::packages::Destination::Machine(decision);
    (Space::from(workspace.clone()), Handed::Went(destination))
}

fn handings(fixture: &Fixture) -> Vec<Handing> {
    fixture.recorded.handings.lock().unwrap().clone()
}

/// The spaces each shutdown's announcement to the hub left out.
fn shutdowns(fixture: &Fixture) -> Vec<HashSet<SpaceId>> {
    fixture.recorded.shutdowns.lock().unwrap().clone()
}

#[tokio::test]
async fn the_queue_admits_nothing_while_the_user_is_away() {
    let fixture = Fixture::new().await;
    let agents = &fixture.agents;
    let presence = agents.presence();
    agents.user_away(&*fixture.daemon, true).await;
    assert!(agents.agent_queue.holds_admission());
    assert!(presence.borrow().away);
    agents.user_away(&*fixture.daemon, false).await;
    assert!(!agents.agent_queue.holds_admission());
    assert!(!presence.borrow().away);
}

/// Record a launch `id` of the agent of `space`, waiting in the queue,
/// whose launch plans `plan`.
fn seed_launch(
    db: &shoal_store::Write<'_>,
    id: &str,
    space: &SpaceId,
    plan: serde_json::Value,
) -> anyhow::Result<()> {
    let launch = seeds::QueueEntry {
        repository: Some("repo".into()),
        space: Some(space.clone()),
        ..seeds::QueueEntry::new(id, QueueKind::Launch, EntryState::Queued)
    };
    let entry = serde_json::json!({"name": id, "agent": "codex", "created_at": 0});
    let record = serde_json::json!({"kind": "launch", "entry": entry, "plan": plan, "env": {}});
    seeds::queue_entry_with(db, &launch, record)
}

#[tokio::test]
async fn a_space_has_something_to_do_while_its_agent_works_waits_to_be_restored_or_to_start() {
    let (fixture, working, idle) = handing_over().await;
    let launching = fixture.workspace("launching").await;
    let preparing = fixture.workspace("preparing").await;
    let state = crate::state::WorkspaceState::Preparing;
    fixture.set_state(&preparing.id, state, None).await;
    let (idle_id, launching_id, preparing_id) =
        (idle.id.clone(), launching.id.clone(), preparing.id.clone());
    (fixture.agents.store)
        .write(move |db| {
            let restore = seeds::QueueEntry {
                repository: Some("repo".into()),
                space: Some(idle_id.clone()),
                execution: Some("execution".into()),
                ..seeds::QueueEntry::new("restore", QueueKind::Restore, EntryState::Queued)
            };
            let entry = serde_json::json!({"name": "restore", "agent": "codex", "created_at": 0, "seen_at": 99});
            seeds::queue_entry_with(db, &restore, serde_json::json!({"kind": "restore", "entry": entry, "env": {}}))?;
            seed_launch(db, "launch", &launching_id, serde_json::json!({"launch": {}}))?;
            // Its space's preparation holds it back, which a package
            // carries.
            seed_launch(db, "prepared", &preparing_id, serde_json::json!({"launch": {}}))?;
            crate::queue::blockers::wait_for_setup(db, &"prepared".into(), &preparing_id);
            Ok(())
        })
        .await
        .unwrap();
    let spaces = (fixture.agents.spaces_to_hand_over(&*fixture.daemon))
        .await
        .unwrap();
    assert_eq!(
        spaces,
        [working.id, idle.id, launching.id, preparing.id].into()
    );
}

#[tokio::test]
async fn a_launch_another_machine_cannot_queue_as_it_is_leaves_its_space_here() {
    let (fixture, working, _) = handing_over().await;
    let (blocked, forked, here) = (
        fixture.workspace("blocked").await,
        fixture.workspace("forked").await,
        fixture.workspace("here").await,
    );
    let ids = (blocked.id.clone(), forked.id.clone(), here.id.clone());
    (fixture.agents.store)
        .write(move |db| {
            let (blocked, forked, here) = &ids;
            seed_launch(db, "blocked", blocked, serde_json::json!({"launch": {}}))?;
            crate::queue::blockers::records::add(
                db,
                &"blocked".into(),
                crate::state::BlockerKind::Launch,
                "local-entry",
            );
            seed_launch(
                db,
                "forked",
                forked,
                serde_json::json!({"launch": {"fork": "s1"}}),
            )?;
            seed_launch(
                db,
                "here",
                here,
                serde_json::json!({"launch": {"here": true}}),
            )
        })
        .await
        .unwrap();
    let spaces = (fixture.agents.spaces_to_hand_over(&*fixture.daemon))
        .await
        .unwrap();
    assert_eq!(spaces, [working.id].into());
}

#[tokio::test]
async fn walking_away_hands_the_spaces_with_work_over_once_until_the_user_is_back() {
    let (fixture, working, _) = handing_over().await;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    agents.user_away(daemon, true).await;
    agents.user_away(daemon, true).await;
    assert_eq!(handings(&fixture), [Handing([working.id.clone()].into())]);
    let presence = *agents.presence().borrow();
    assert!(
        !presence.handing_over && presence.handed_over,
        "{presence:?}"
    );
    assert!(agents.agent_queue.holds_admission());
    assert_eq!(fixture.recorded.stays.load(Ordering::SeqCst), 0);
    // Back, the machine admits work and retires what went.
    agents.user_away(daemon, false).await;
    assert!(!agents.agent_queue.holds_admission());
    assert!(!agents.presence().borrow().handed_over);
    assert_eq!(fixture.recorded.stays.load(Ordering::SeqCst), 1);
    // The next absence hands over again.
    agents.user_away(daemon, true).await;
    assert_eq!(handings(&fixture).len(), 2);
}

#[tokio::test]
async fn a_shutdown_after_walking_away_hands_nothing_over_again() {
    let (fixture, working, _) = handing_over().await;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    fixture.recorded.handed.lock().unwrap().push(went(&working));
    agents.user_away(daemon, true).await;
    (agents.stop_for_system_shutdown(daemon, Duration::from_secs(60))).await;
    // The shutdown hands nothing over; the hub waits for the machine.
    assert_eq!(handings(&fixture).len(), 1);
    assert_eq!(shutdowns(&fixture).len(), 1);
}

#[tokio::test]
async fn a_shutdown_names_the_spaces_with_work_before_its_stop() {
    let (fixture, working, _) = handing_over().await;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    (agents.stop_for_system_shutdown(daemon, Duration::from_secs(60))).await;
    assert_eq!(shutdowns(&fixture), [[working.id.clone()].into()]);
}

#[tokio::test]
async fn a_machine_that_hands_nothing_over_only_holds_its_queue() {
    let (fixture, _, _) = handing_over().await;
    fixture.recorded.hands_over.store(false, Ordering::SeqCst);
    fixture.agents.user_away(&*fixture.daemon, true).await;
    assert!(handings(&fixture).is_empty());
    assert!(fixture.agents.agent_queue.holds_admission());
}

#[tokio::test]
async fn a_sleep_does_not_wait_for_a_hand_over_under_way() {
    let (fixture, _, _) = handing_over().await;
    let under_way = fixture.agents.presences.handing.lock().await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    (fixture.agents)
        .hand_over_before_sleep(&*fixture.daemon, deadline)
        .await;
    drop(under_way);
    assert!(handings(&fixture).is_empty());
}

/// Where the hub says `workspace` stays.
fn stayed(workspace: &Workspace) -> (Space, Handed) {
    let why = "its package did not reach the hub in time";
    (Space::from(workspace.clone()), Handed::Stayed(why.into()))
}

/// The machine sleeps and wakes, as the sleep lock acts on it.
async fn sleep_and_wake(fixture: &Fixture) {
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    agents.machine_asleep(true);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    agents.hand_over_before_sleep(daemon, deadline).await;
    agents.machine_asleep(false);
    agents.come_back(daemon).await;
}

#[tokio::test]
async fn a_space_a_sleep_stopped_that_stayed_resumes_on_wake() {
    let (fixture, working, _) = handing_over().await;
    fixture
        .recorded
        .handed
        .lock()
        .unwrap()
        .push(stayed(&working));
    sleep_and_wake(&fixture).await;
    assert_eq!(handings(&fixture), [Handing([working.id.clone()].into())]);
    assert!(!fixture.agents.agent_queue.holds_admission());
}

#[tokio::test]
async fn a_wake_during_a_hand_over_the_sleep_froze_admits_work_once_it_ends() {
    let (fixture, working, _) = handing_over().await;
    fixture
        .recorded
        .handed
        .lock()
        .unwrap()
        .push(stayed(&working));
    let sending = fixture.recorded.handing_gate.write().await;
    let walking_away = tokio::spawn({
        let (agents, daemon) = (fixture.agents.clone(), fixture.daemon.clone());
        async move { agents.user_away(&*daemon, true).await }
    });
    guard(
        "the hand-over's start",
        fixture.recorded.handing_started.notified(),
    )
    .await;
    sleep_and_wake(&fixture).await;
    drop(sending);
    walking_away.await.unwrap();
    // The user stays away, so only their absence holds the queue.
    assert!(!fixture.agents.agent_queue.suspended());
    assert_eq!(fixture.recorded.stays.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_shutdown_during_a_walk_away_hand_over_does_not_wait_for_it() {
    let (fixture, working, _) = handing_over().await;
    let sending = fixture.recorded.handing_gate.write().await;
    let walking_away = tokio::spawn({
        let (agents, daemon) = (fixture.agents.clone(), fixture.daemon.clone());
        async move { agents.user_away(&*daemon, true).await }
    });
    guard(
        "the hand-over's start",
        fixture.recorded.handing_started.notified(),
    )
    .await;
    // The shutdown's announcement waits at the gate too, so it gets there
    // only if it did not wait for the hand-over.
    let shutdown = tokio::spawn({
        let (agents, daemon) = (fixture.agents.clone(), fixture.daemon.clone());
        async move {
            let window = Duration::from_secs(60);
            agents.stop_for_system_shutdown(&*daemon, window).await
        }
    });
    guard(
        "the hand-over's start",
        fixture.recorded.handing_started.notified(),
    )
    .await;
    drop(sending);
    shutdown.await.unwrap();
    walking_away.await.unwrap();
    assert_eq!(shutdowns(&fixture), [[working.id.clone()].into()]);
}

#[tokio::test]
async fn coming_back_after_a_shutdown_stopped_work_keeps_its_hold() {
    let (fixture, _, _) = handing_over().await;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    agents.user_away(daemon, true).await;
    (agents.stop_for_system_shutdown(daemon, Duration::from_secs(60))).await;
    agents.user_away(daemon, false).await;
    assert!(agents.agent_queue.holds_admission());
    assert_eq!(fixture.recorded.stays.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_space_whose_restore_waits_for_the_queue_has_something_to_do() {
    let (fixture, working, idle) = handing_over().await;
    let stopped = shoal_ids::execution_ids::ExecutionId::from("stopped");
    let record = r#"{"agent":"claude","mode":"worker","stage":"stopped"}"#;
    (fixture
        .agents
        .seed_saved_json(&*fixture.daemon, &idle.id, &stopped, record))
    .await
    .unwrap();
    (fixture
        .agents
        .seed_restore_request(&*fixture.daemon, &stopped, Default::default()))
    .await
    .unwrap();
    let spaces = (fixture.agents.spaces_to_hand_over(&*fixture.daemon))
        .await
        .unwrap();
    assert_eq!(spaces, [working.id, idle.id].into());
}

#[tokio::test]
async fn a_done_space_s_restore_request_waits_for_resume() {
    let fixture = Fixture::new().await;
    let finished = fixture.workspace("finished").await;
    let stopped = shoal_ids::execution_ids::ExecutionId::from("stopped");
    let record = r#"{"agent":"claude","mode":"worker","stage":"stopped"}"#;
    (fixture
        .agents
        .seed_saved_json(&*fixture.daemon, &finished.id, &stopped, record))
    .await
    .unwrap();
    (fixture
        .agents
        .seed_restore_request(&*fixture.daemon, &stopped, Default::default()))
    .await
    .unwrap();
    let handing = || fixture.agents.spaces_to_hand_over(&*fixture.daemon);
    assert_eq!(handing().await.unwrap(), [finished.id.clone()].into());
    fixture.update_space(&finished.id, shoal_protocol::test_support::finish);
    let spaces = handing().await.unwrap();
    assert!(spaces.is_empty(), "{spaces:?}");
}

#[tokio::test]
async fn a_space_whose_restore_starts_has_something_to_do() {
    let (fixture, working, idle) = handing_over().await;
    let idle_id = idle.id.clone();
    (fixture.agents.store)
        .write(move |db| {
            let restore = seeds::QueueEntry {
                repository: Some("repo".into()),
                space: Some(idle_id.clone()),
                execution: Some("execution".into()),
                ..seeds::QueueEntry::new("restore", QueueKind::Restore, EntryState::Starting)
            };
            let entry = serde_json::json!({"name": "restore", "agent": "codex", "created_at": 0, "seen_at": 99});
            seeds::queue_entry_with(db, &restore, serde_json::json!({"kind": "restore", "entry": entry, "env": {}}))?;
            Ok(())
        })
        .await
        .unwrap();
    let spaces = (fixture.agents.spaces_to_hand_over(&*fixture.daemon))
        .await
        .unwrap();
    assert_eq!(spaces, [working.id, idle.id].into());
}

/// A launch the queue admitted starts its agent here, so its space stays:
/// no package carries a starting launch.
#[tokio::test]
async fn a_space_whose_launch_starts_here_stays() {
    let (fixture, working, _) = handing_over().await;
    let starting = fixture.workspace("starting").await;
    let id = starting.id.clone();
    (fixture.agents.store)
        .write(move |db| {
            let launch = seeds::QueueEntry {
                repository: Some("repo".into()),
                space: Some(id.clone()),
                ..seeds::QueueEntry::new("launch", QueueKind::Launch, EntryState::Starting)
            };
            let entry = serde_json::json!({"name": "launch", "agent": "codex", "created_at": 0, "seen_at": 99});
            let record = serde_json::json!({"kind": "launch", "entry": entry, "plan": {"launch": {}}, "env": {}});
            seeds::queue_entry_with(db, &launch, record)
        })
        .await
        .unwrap();
    let spaces = (fixture.agents.spaces_to_hand_over(&*fixture.daemon))
        .await
        .unwrap();
    assert_eq!(spaces, [working.id].into());
}

/// A restore the queue admitted before the hand-over held it, whose agent
/// registered as the selection read the spaces: its queue entry is gone and
/// its agent has yet to report its state.
async fn restore_registers(fixture: &Fixture) -> Workspace {
    let restored = fixture.workspace("restored").await;
    fixture.agent_registers(&restored.id, "restored").await;
    restored
}

#[tokio::test]
async fn walking_away_hands_over_a_space_whose_restore_registers_during_the_selection() {
    let (fixture, working, _) = handing_over().await;
    let restored = restore_registers(&fixture).await;
    fixture.agents.user_away(&*fixture.daemon, true).await;
    assert_eq!(
        handings(&fixture),
        [Handing([working.id, restored.id].into())]
    );
}

#[tokio::test]
async fn a_space_whose_agent_reported_its_state_is_no_longer_starting() {
    let (fixture, working, _) = handing_over().await;
    let restored = restore_registers(&fixture).await;
    let space = SpaceSelector::id(&restored.id);
    let execution = Some("restored".into());
    (fixture.agents)
        .set_agent_state(&*fixture.daemon, &space, AgentState::Idle, execution, None)
        .await
        .unwrap();
    let spaces = (fixture.agents.spaces_to_hand_over(&*fixture.daemon))
        .await
        .unwrap();
    assert_eq!(spaces, [working.id].into());
}

/// An agent whose tool reports no state, such as a configured command,
/// has nothing to do once it started.
#[tokio::test]
async fn a_started_agent_that_reports_no_state_is_not_starting() {
    let (fixture, working, _) = handing_over().await;
    let quiet = fixture.workspace("quiet").await;
    let id = quiet.id.clone();
    (fixture.agents.store)
        .write(move |db| {
            let mut run = shoal_protocol::test_support::execution("quiet", id.as_str());
            run.agent = Some("pi".into());
            run.child = Some(shoal_protocol::processes::Identity {
                pid: 7,
                birth: "birth".into(),
                unique: None,
            });
            shoal_store::test_support::seeds::execution(db, &run)
        })
        .await
        .unwrap();
    let spaces = (fixture.agents.spaces_to_hand_over(&*fixture.daemon))
        .await
        .unwrap();
    assert_eq!(spaces, [working.id].into());
}

/// A launch whose agent registered is no longer held here: the stop saves
/// its agent, which the package carries.
#[tokio::test]
async fn a_space_whose_launch_registered_is_handed_over() {
    let (fixture, working, _) = handing_over().await;
    let starting = fixture.workspace("starting").await;
    let id = starting.id.clone();
    (fixture.agents.store)
        .write(move |db| {
            let launch = seeds::QueueEntry {
                repository: Some("repo".into()),
                space: Some(id.clone()),
                ..seeds::QueueEntry::new("launch", QueueKind::Launch, EntryState::Starting)
            };
            let entry = serde_json::json!({"name": "launch", "agent": "codex", "created_at": 0, "seen_at": 99});
            let record = serde_json::json!({"kind": "launch", "entry": entry, "plan": {"launch": {}}, "env": {}});
            seeds::queue_entry_with(db, &launch, record)
        })
        .await
        .unwrap();
    fixture.agent_registers(&starting.id, "launched").await;
    let spaces = (fixture.agents.spaces_to_hand_over(&*fixture.daemon))
        .await
        .unwrap();
    assert_eq!(spaces, [working.id, starting.id].into());
}
