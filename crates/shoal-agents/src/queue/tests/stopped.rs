use crate::execution::recovery;
use crate::protocol::QueuedLaunches;
use crate::{executions::StopRequest, state::QueueKind::Restore};
use shoal_core::test_support::stalls::guard;
use shoal_selectors::Selector;

use super::*;

/// The selector of the space named `name`.
fn named(fixture: &Fixture, name: &str) -> SpaceSelector {
    let spaces = fixture.recorded.spaces.lock().unwrap();
    let space = spaces.iter().find(|space| space.name == name).unwrap();
    SpaceSelector::id(&space.id)
}

/// The variables the restores of these tests start with.
fn herdr() -> BTreeMap<String, String> {
    BTreeMap::from([("HERDR_ENV".into(), "1".into())])
}

/// Save the record of an agent stopped as `execution` in the space `id`.
async fn stop(fixture: &Fixture, id: &SpaceId, execution: &str, record: &str) {
    let execution = ExecutionId::from(execution);
    (fixture
        .agents
        .seed_saved_json(&*fixture.daemon, id, &execution, record))
    .await
    .unwrap();
}

/// Forget what `execution` saved, as a restore that took it does.
pub(super) async fn restored(fixture: &Fixture, execution: &str) {
    let execution = ExecutionId::from(execution);
    (fixture
        .agents
        .forget_saved_for_test(&*fixture.daemon, &[execution]))
    .await
    .unwrap();
}

/// Whether the agent stopped as `execution` is still saved.
async fn saved(fixture: &Fixture, execution: &str) -> bool {
    let execution = ExecutionId::from(execution);
    fixture.agents.saved_record(&execution).await.is_some()
}

const STOPPED: &str = r#"{"agent":"claude","mode":"worker","stage":"stopped"}"#;

pub(super) async fn queued_restore(fixture: &Fixture) -> (Workspace, QueueEntry) {
    let work = fixture.workspace("other").await;
    stop(fixture, &work.id, "other-agent", STOPPED).await;
    let entry = fixture
        .agents
        .queue_stopped_restore(
            &*fixture.daemon,
            &SpaceSelector::id(&work.id),
            &"other-agent".into(),
            herdr(),
        )
        .await
        .unwrap();
    (work, entry)
}

/// Save the record and restore request a signal stop leaves.
async fn signal_stop(fixture: &Fixture, id: &SpaceId, execution: &str) {
    stop(fixture, id, execution, STOPPED).await;
    (fixture
        .agents
        .seed_restore_request(&*fixture.daemon, &execution.into(), herdr()))
    .await
    .unwrap();
}

/// The variables the restore requested for `execution` starts with.
async fn requested(
    fixture: &Fixture,
    workspace: &Workspace,
    execution: &str,
) -> Option<BTreeMap<String, String>> {
    (fixture.agents.restore_requests_of(&workspace.id).await)
        .into_iter()
        .find_map(|(id, env)| (id == execution).then_some(env))
}

#[tokio::test]
async fn resumed_agents_start_from_the_daemon_as_slots_free() {
    let fixture = Fixture::new().await;
    fixture
        .recorded
        .check_reopen_gate
        .store(true, std::sync::atomic::Ordering::Relaxed);
    limit_globally(&fixture, 2);
    let mut workspaces = Vec::new();
    for name in ["one", "two", "three"] {
        let workspace = fixture.workspace(name).await;
        stop(&fixture, &workspace.id, &format!("{name}-agent"), STOPPED).await;
        workspaces.push(workspace);
    }
    // Three stopped agents exceed the limit, but a queued restore holds no
    // slot until it is admitted.
    let mut entries = Vec::new();
    for workspace in &workspaces {
        let execution = ExecutionId::from(format!("{}-agent", workspace.name));
        let entry = fixture
            .agents
            .queue_stopped_restore(
                &*fixture.daemon,
                &SpaceSelector::id(&workspace.id),
                &execution,
                herdr(),
            )
            .await
            .unwrap();
        assert_eq!(
            entry.execution.as_ref().map(ExecutionId::as_str),
            Some(execution.as_str())
        );
        entries.push(entry);
    }
    let order: Vec<_> = workspaces
        .iter()
        .enumerate()
        .map(|(i, w)| (w.id.clone(), i))
        .collect();
    assert_eq!(*fixture.recorded.reopened.lock().unwrap(), order);
    assert_eq!(
        *fixture.recorded.settled.lock().unwrap(),
        workspaces.iter().map(|w| w.id.clone()).collect::<Vec<_>>()
    );
    // Queueing again keeps the restore's place.
    let again = fixture
        .agents
        .queue_stopped_restore(
            &*fixture.daemon,
            &named(&fixture, "one"),
            &ExecutionId::from("one-agent"),
            herdr(),
        )
        .await
        .unwrap();
    assert_eq!(again.id, entries[0].id);

    dispatch(&fixture).await;
    assert!(started(&entries[0].id) && started(&entries[1].id));
    assert!(!started(&entries[2].id));
    assert_eq!(
        queue(&fixture).await,
        [
            ("one".into(), Restore, Starting),
            ("two".into(), Restore, Starting),
            ("three".into(), Restore, Queued),
        ]
    );

    // The first agent ran and ended, which frees its slot.
    fixture
        .agents
        .consume_queue_entry(&entries[0].id, &workspaces[0].id)
        .await;
    restored(&fixture, "one-agent").await;
    dispatch(&fixture).await;
    assert!(started(&entries[2].id));
}

#[tokio::test]
async fn a_restore_started_now_starts_beyond_the_limit() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let workspace = fixture.workspace("work").await;
    // A launch takes the only slot before the agent stops.
    assert!(admitted(&add(&fixture, "busy").await));
    stop(&fixture, &workspace.id, "agent", STOPPED).await;
    let now = fixture
        .agents
        .start_stopped_restore(
            &*fixture.daemon,
            &named(&fixture, "work"),
            &ExecutionId::from("agent"),
            herdr(),
        )
        .await
        .unwrap();
    assert_eq!(now.state, Starting);
    assert!(started(&now.id));
}

#[tokio::test]
async fn only_an_ended_execution_with_a_record_can_be_queued() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("work").await;
    fixture
        .agents
        .queue_stopped_restore(
            &*fixture.daemon,
            &named(&fixture, "work"),
            &ExecutionId::from("absent"),
            herdr(),
        )
        .await
        .unwrap_err();
    let (running, _connection) = connected_agent(&fixture, &workspace).await;
    stop(&fixture, &workspace.id, running.as_str(), STOPPED).await;
    fixture
        .agents
        .queue_stopped_restore(
            &*fixture.daemon,
            &named(&fixture, "work"),
            &running,
            herdr(),
        )
        .await
        .unwrap_err();
}

/// The record of an agent stopped between turns.
const IDLE: &str = r#"{"agent":"claude","mode":"worker","stage":"stopped","turn":"idle"}"#;

/// The queued entry restoring `execution`.
async fn entry(fixture: &Fixture, execution: &str) -> QueueEntry {
    fixture
        .agents
        .queue_entries(&*fixture.daemon)
        .await
        .unwrap()
        .into_iter()
        .find(|entry| entry.execution.as_ref().map(ExecutionId::as_str) == Some(execution))
        .unwrap()
}

/// The record of an agent load stopped mid-turn.
const LOAD_STOPPED: &str = r#"{"agent":"claude","mode":"worker","stage":"stopped",
    "cause":{"kind":"pressure","load":"memory"},"for_load":true}"#;

/// Leave the restores of agents load stopped mid-turn in each of
/// `workspaces`, as their sessions' end requested them, to the daemon.
async fn load_stops(fixture: &Fixture, workspaces: &[&Workspace]) {
    for workspace in workspaces {
        let execution = format!("{}-agent", workspace.name);
        signal_stop(fixture, &workspace.id, &execution).await;
        stop(fixture, &workspace.id, &execution, LOAD_STOPPED).await;
    }
}

/// A restore the daemon starts of an agent load stopped mid-turn waits for
/// healthy readings, one restore per healthy interval, as a waiting
/// wrapper's does.
#[tokio::test]
async fn a_daemon_started_restore_after_a_load_stop_waits_for_healthy_readings() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 4);
    let first = fixture.workspace("first").await;
    let second = fixture.workspace("second").await;
    load_stops(&fixture, &[&first, &second]).await;

    // Free slots alone do not restore them.
    dispatch(&fixture).await;
    assert_eq!(
        queue(&fixture).await,
        [
            ("first".into(), Restore, Queued),
            ("second".into(), Restore, Queued)
        ]
    );
    // Pressure that returns withdraws the readings before the pass.
    publish_recovery(&fixture);
    fixture.agents.overload_recovery().reset();
    dispatch(&fixture).await;
    assert!(!started(&entry(&fixture, "first-agent").await.id));

    // Each healthy interval restores one of them.
    publish_recovery(&fixture);
    dispatch(&fixture).await;
    assert!(started(&entry(&fixture, "first-agent").await.id));
    assert_eq!(entry(&fixture, "second-agent").await.state, Queued);
    publish_recovery(&fixture);
    dispatch(&fixture).await;
    assert!(started(&entry(&fixture, "second-agent").await.id));
}

/// The record of an agent the OOM killer ended mid-turn.
const OOM_KILLED: &str = r#"{"agent":"claude","mode":"worker","stage":"stopped",
    "cause":{"kind":"oom_kill"}}"#;

/// The record of an agent the OOM killer ended between turns.
const OOM_KILLED_IDLE: &str = r#"{"agent":"claude","mode":"worker","stage":"stopped",
    "turn":"idle","cause":{"kind":"oom_kill"}}"#;

/// Leave the restore of an agent the OOM killer ended mid-turn in
/// `workspace`, killed `kills` times since its last finished turn, the last
/// time `ago`, to the daemon, which counted each kill as its wrapper reported
/// it.
async fn oom_killed(fixture: &Fixture, workspace: &Workspace, kills: u32, ago: Duration) {
    oom_killed_as(fixture, workspace, OOM_KILLED, kills, ago).await;
}

/// [`oom_killed`] with the stop's `record`.
async fn oom_killed_as(
    fixture: &Fixture,
    workspace: &Workspace,
    record: &str,
    kills: u32,
    ago: Duration,
) {
    let execution = format!("{}-agent", workspace.name);
    signal_stop(fixture, &workspace.id, &execution).await;
    stop(fixture, &workspace.id, &execution, record).await;
    let (id, at) = (workspace.id.clone(), crate::time::UnixTime::now() - ago);
    (fixture.agents.store)
        .write(move |tx| {
            for kill in 1..=kills {
                let ended = match kill == kills {
                    true => execution.clone(),
                    false => format!("{execution}-{kill}"),
                };
                crate::oom_kills::record(tx, &id, &ended.into(), at);
            }
            Ok(())
        })
        .await
        .unwrap();
}

/// An agent the OOM killer ended mid-turn needs no update, but its restore
/// waits for memory to recover, as one memory protection stopped does.
#[tokio::test]
async fn a_restore_after_an_oom_kill_waits_for_healthy_readings() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 4);
    let killed = fixture.workspace("killed").await;
    oom_killed(&fixture, &killed, 1, Duration::ZERO).await;

    dispatch(&fixture).await;
    assert!(!started(&entry(&fixture, "killed-agent").await.id));
    publish_recovery(&fixture);
    dispatch(&fixture).await;
    assert!(started(&entry(&fixture, "killed-agent").await.id));
}

/// An agent the OOM killer ended while its wrapper could not reach the
/// daemon, which counted no kill, still waits for healthy readings taken
/// after the kill, and the kill counts toward the backoff of the next.
#[tokio::test]
async fn a_restore_after_an_uncounted_oom_kill_waits_for_healthy_readings() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 4);
    let killed = fixture.workspace("killed").await;
    publish_recovery(&fixture);
    oom_killed(&fixture, &killed, 0, Duration::ZERO).await;

    dispatch(&fixture).await;
    assert!(!started(&entry(&fixture, "killed-agent").await.id));
    let counted = fixture.agents.counted_oom_kills(&killed.id);
    assert_eq!(counted.map(|counted| counted.kills), Some(1));
    publish_recovery(&fixture);
    dispatch(&fixture).await;
    assert!(started(&entry(&fixture, "killed-agent").await.id));
}

/// A kill the daemon did not hear of after one it counted is the second,
/// whose backoff holds the restore back despite healthy readings.
#[tokio::test]
async fn an_uncounted_oom_kill_after_a_counted_one_backs_off() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 4);
    let killed = fixture.workspace("killed").await;
    oom_killed(&fixture, &killed, 0, Duration::ZERO).await;
    let id = killed.id.clone();
    (fixture.agents.store)
        .write(move |tx| {
            let earlier = "killed-agent-earlier".into();
            crate::oom_kills::record(tx, &id, &earlier, crate::time::UnixTime::now());
            Ok(())
        })
        .await
        .unwrap();

    publish_recovery(&fixture);
    dispatch(&fixture).await;
    let counted = fixture.agents.counted_oom_kills(&killed.id);
    assert_eq!(counted.map(|counted| counted.kills), Some(2));
    publish_recovery(&fixture);
    dispatch(&fixture).await;
    assert!(!started(&entry(&fixture, "killed-agent").await.id));
}

/// An agent the OOM killer ended between turns waits for an update, then
/// for healthy readings, whose withdrawal before it starts returns it to its
/// place.
#[tokio::test]
async fn an_idle_restore_after_an_oom_kill_binds_the_readings_after_its_update() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 4);
    let killed = fixture.workspace("killed").await;
    oom_killed_as(&fixture, &killed, OOM_KILLED_IDLE, 1, Duration::ZERO).await;
    publish_recovery(&fixture);
    dispatch(&fixture).await;
    assert_eq!(entry(&fixture, "killed-agent").await.state, Queued);

    fixture
        .recorded
        .updated
        .lock()
        .unwrap()
        .push(killed.id.clone());
    publish_recovery(&fixture);
    dispatch(&fixture).await;
    let admitted = entry(&fixture, "killed-agent").await;
    assert_eq!(admitted.state, Starting);

    fixture.agents.overload_recovery().reset();
    let refused = fixture.agents.reserve_queue_entry(&admitted.id).await;
    assert!(refused.is_err());
    assert_eq!(entry(&fixture, "killed-agent").await.state, Queued);
}

/// An agent the OOM killer ended again before it finished a turn waits out
/// its backoff before healthy readings restore it.
#[tokio::test]
async fn a_repeated_oom_kill_holds_the_restore_back_for_its_backoff() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 4);
    let recent = fixture.workspace("recent").await;
    oom_killed(&fixture, &recent, 2, Duration::ZERO).await;
    let earlier = fixture.workspace("earlier").await;
    oom_killed(&fixture, &earlier, 2, Duration::from_secs(6 * 60)).await;

    publish_recovery(&fixture);
    dispatch(&fixture).await;
    assert!(started(&entry(&fixture, "earlier-agent").await.id));
    publish_recovery(&fixture);
    dispatch(&fixture).await;
    let held = entry(&fixture, "recent-agent").await;
    assert!(!started(&held.id));
    assert!(
        matches!(held.held_by(), Some(HeldBy::OomBackoff { kills: 2, .. })),
        "{:?}",
        held.wait
    );
}

/// A stop, reload or unsafe reading after healthy readings admitted a
/// restore the daemon starts returns it to its place as its agent takes
/// over, and the next healthy interval admits it again.
#[tokio::test]
async fn readings_withdrawn_before_a_daemon_started_load_restore_runs_return_it() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 4);
    let loaded = fixture.workspace("loaded").await;
    load_stops(&fixture, &[&loaded]).await;
    publish_recovery(&fixture);
    dispatch(&fixture).await;
    let admitted = entry(&fixture, "loaded-agent").await;
    assert_eq!(admitted.state, Starting);

    fixture.agents.overload_recovery().reset();
    let refused = fixture.agents.reserve_queue_entry(&admitted.id).await;
    assert!(refused.is_err());
    assert_eq!(entry(&fixture, "loaded-agent").await.state, Queued);

    publish_recovery(&fixture);
    dispatch(&fixture).await;
    let readmitted = entry(&fixture, "loaded-agent").await;
    assert_eq!(readmitted.state, Starting);
    assert!(
        fixture
            .agents
            .reserve_queue_entry(&readmitted.id)
            .await
            .is_ok()
    );
}

/// A daemon restart returns the restore of the agent of `workspace`, which
/// the daemon starts and the previous daemon's healthy readings admitted, to
/// its place, where it waits for the new daemon's.
async fn restart_returns_admitted_restore(fixture: Fixture, workspace: &Workspace) {
    let name = format!("{}-agent", workspace.name);
    publish_recovery(&fixture);
    dispatch(&fixture).await;
    let admitted = entry(&fixture, &name).await;
    assert_eq!(admitted.state, Starting);

    let restarted = fixture.restart().await;
    limit_globally(&restarted, 4);
    restarted.agents.return_recovery_starts().await.unwrap();

    assert_eq!(entry(&restarted, &name).await.state, Queued);
    assert!(
        restarted
            .agents
            .reserve_queue_entry(&admitted.id)
            .await
            .is_err()
    );
    dispatch(&restarted).await;
    assert_eq!(entry(&restarted, &name).await.state, Queued);
    publish_recovery(&restarted);
    dispatch(&restarted).await;
    assert_eq!(entry(&restarted, &name).await.state, Starting);
}

#[tokio::test]
async fn a_daemon_restart_returns_an_admitted_load_restore_to_its_place() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 4);
    let loaded = fixture.workspace("loaded").await;
    load_stops(&fixture, &[&loaded]).await;
    restart_returns_admitted_restore(fixture, &loaded).await;
}

#[tokio::test]
async fn a_daemon_restart_returns_an_admitted_oom_restore_to_its_place() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 4);
    let killed = fixture.workspace("killed").await;
    oom_killed(&fixture, &killed, 1, Duration::ZERO).await;
    restart_returns_admitted_restore(fixture, &killed).await;
}

#[tokio::test]
async fn a_daemon_restart_returns_an_admitted_idle_oom_restore_to_its_place() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 4);
    let killed = fixture.workspace("killed").await;
    oom_killed_as(&fixture, &killed, OOM_KILLED_IDLE, 1, Duration::ZERO).await;
    fixture
        .recorded
        .updated
        .lock()
        .unwrap()
        .push(killed.id.clone());
    restart_returns_admitted_restore(fixture, &killed).await;
}

/// Disabling recovery leaves a restore the daemon would start after a load
/// stop for `shoal resume`, keeping the agent's record.
#[tokio::test]
async fn disabling_recovery_leaves_a_daemon_started_load_restore_for_shoal_restore() {
    let fixture = Fixture::new().await;
    let loaded = fixture.workspace("loaded").await;
    let idle = fixture.workspace("idle").await;
    load_stops(&fixture, &[&loaded]).await;
    signal_stop(&fixture, &idle.id, "idle-agent").await;
    stop(&fixture, &idle.id, "idle-agent", IDLE).await;
    fixture.configure(
        "[machine]\nmax_heavy_agents = 4\n[machine.overload.disk]\nenabled = false\n\
         [machine.overload.recovery]\nenabled = false",
    );

    dispatch(&fixture).await;

    // An idle stop's restore does not follow the recovery policy.
    assert_eq!(queue(&fixture).await, [("idle".into(), Restore, Queued)]);
    assert!(saved(&fixture, "loaded-agent").await);
    let blocked = told(&fixture, AlertKind::RecoveryBlocked);
    assert!(
        (blocked.iter())
            .any(|message| message
                .contains(&format!("shoal resume {}", Selector::from(loaded.number)))),
        "{blocked:?}"
    );
}

/// Leaving the restores recovery no longer starts deletes and tells, in
/// one write, only those still waiting: one admitted meanwhile goes on.
#[tokio::test]
async fn leaving_restores_deletes_and_alerts_only_those_still_waiting() {
    use crate::queue::stopped::{automatic_restores, leave_restores};
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let (first, second) = (
        fixture.workspace("first").await,
        fixture.workspace("second").await,
    );
    load_stops(&fixture, &[&first, &second]).await;
    dispatch(&fixture).await;
    let left = automatic_restores(&fixture.agents.store.state(), Queued);
    assert_eq!(left.len(), 2);
    publish_recovery(&fixture);
    dispatch(&fixture).await;
    let entries = live(&fixture).await;
    let starting: Vec<_> = (entries.iter())
        .filter(|entry| entry.state == Starting)
        .filter_map(|entry| entry.space_id.clone())
        .collect();
    assert_eq!(starting.len(), 1, "{entries:?}");
    let waiting = [&first.id, &second.id]
        .into_iter()
        .find(|id| **id != starting[0]);
    let waiting = waiting.unwrap().clone();

    let alerting = fixture.agents.alerting().await;
    let follow_ups = (fixture.agents.store)
        .write(move |tx| leave_restores(tx, &alerting, &left))
        .await
        .unwrap();

    let alerted = shoal_daemon_base::notifications::Alerted {
        user: true,
        ..Default::default()
    };
    assert_eq!(follow_ups, crate::follow_ups::FollowUps::alerted(alerted));
    let remaining: Vec<_> = (live(&fixture).await.into_iter())
        .filter_map(|entry| entry.space_id)
        .collect();
    assert_eq!(remaining, starting);
    let alerts = fixture.user_alerts();
    let blocked: Vec<_> = (alerts.iter())
        .filter(|(kind, ..)| *kind == AlertKind::RecoveryBlocked)
        .map(|(_, space, _)| space.clone())
        .collect();
    assert_eq!(blocked, [Some(waiting)], "{alerts:?}");
}

/// A chat's agent stopped between turns waits for an update before its
/// restore, as a workspace's does.
#[tokio::test]
async fn a_signal_stopped_idle_chat_agent_waits_for_an_update() {
    let fixture = Fixture::new().await;
    let repo = fixture.repository().await;
    let chat = fixture.chat_in("talk", "chat", Some(&repo)).await;
    signal_stop(&fixture, &chat, "idle-agent").await;
    stop(&fixture, &chat, "idle-agent", IDLE).await;

    dispatch(&fixture).await;

    let waiting = entry(&fixture, "idle-agent").await;
    assert!(waiting.waits_for_update() && waiting.state == Queued);
}

#[tokio::test]
async fn resuming_an_agent_its_wrapper_waits_for_admits_the_wrappers_restore() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let mut workspaces = Vec::new();
    for name in ["idle", "resumed", "now"] {
        workspaces.push(fixture.workspace(name).await);
    }
    let agents = stopped_agents(&fixture, &workspaces.iter().collect::<Vec<_>>()).await;
    let mut restoring = Vec::new();
    for (workspace, (execution, _)) in workspaces.iter().zip(&agents) {
        stop(&fixture, &workspace.id, execution.as_str(), IDLE).await;
        restoring.push(await_restore(&fixture, execution).await);
    }
    dispatch(&fixture).await;
    let waiting = entry(&fixture, agents[1].0.as_str()).await;
    assert!(waiting.waits_for_update() && waiting.state == Queued);

    // The wrapper's restore keeps its place and waits only for a slot.
    let resumed = fixture
        .agents
        .queue_stopped_restore(
            &*fixture.daemon,
            &named(&fixture, "resumed"),
            &agents[1].0,
            herdr(),
        )
        .await
        .unwrap();
    assert_eq!(resumed.id, waiting.id);
    assert!(
        !entry(&fixture, agents[1].0.as_str())
            .await
            .waits_for_update()
    );
    dispatch(&fixture).await;
    let mut restoring = restoring.into_iter();
    let idle = restoring.next().unwrap();
    assert_eq!(
        guard("the restore", restoring.next().unwrap())
            .await
            .unwrap()
            .unwrap(),
        Grant::Queue
    );
    assert!(
        entry(&fixture, agents[0].0.as_str())
            .await
            .waits_for_update()
    );

    // Started now, it goes beyond the limit in its wrapper.
    let now = fixture
        .agents
        .start_stopped_restore(
            &*fixture.daemon,
            &named(&fixture, "now"),
            &agents[2].0,
            herdr(),
        )
        .await
        .unwrap();
    assert_eq!(now.state, Starting);
    assert_eq!(
        guard("the restore", restoring.next().unwrap())
            .await
            .unwrap()
            .unwrap(),
        Grant::Queue
    );
    assert!(!started(&now.id) && !idle.is_finished());
    assert_eq!(
        fixture
            .agents
            .queue_entries(&*fixture.daemon,)
            .await
            .unwrap()
            .len(),
        3
    );
}

#[tokio::test]
async fn restores_leave_the_queue_once_resolved_or_cancelled() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let busy = fixture.workspace("busy").await;
    let (_running, _connection) = connected_agent(&fixture, &busy).await;
    let workspace = fixture.workspace("work").await;
    stop(&fixture, &workspace.id, "resumed", STOPPED).await;
    stop(&fixture, &workspace.id, "kept", STOPPED).await;
    for execution in ["resumed", "kept"] {
        fixture
            .agents
            .queue_stopped_restore(
                &*fixture.daemon,
                &named(&fixture, "work"),
                &execution.into(),
                herdr(),
            )
            .await
            .unwrap();
    }
    // Resuming the agent another way consumes its record.
    restored(&fixture, "resumed").await;
    dispatch(&fixture).await;
    assert_eq!(queue(&fixture).await, [("work".into(), Restore, Queued)]);

    // A stop cancels the restore and leaves the agent stopped.
    fixture
        .agents
        .stop_space(
            &*fixture.daemon,
            &named(&fixture, "work"),
            StopRequest::manual(),
        )
        .await
        .unwrap();
    assert!(queue(&fixture).await.is_empty());
    assert!(saved(&fixture, "kept").await);
}

#[tokio::test]
async fn a_restore_whose_agent_never_starts_expires_and_says_so() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let workspace = fixture.workspace("work").await;
    stop(&fixture, &workspace.id, "agent", STOPPED).await;
    let entry = fixture
        .agents
        .queue_stopped_restore(
            &*fixture.daemon,
            &named(&fixture, "work"),
            &ExecutionId::from("agent"),
            herdr(),
        )
        .await
        .unwrap();
    dispatch(&fixture).await;
    assert!(started(&entry.id));
    abandon_starts(&fixture).await;

    dispatch(&fixture).await;
    assert!(queue(&fixture).await.is_empty());
    assert!(!told(&fixture, AlertKind::QueueFailed).is_empty());
    // The agent stays stopped for `shoal resume`.
    assert!(saved(&fixture, "agent").await);
}

#[tokio::test]
async fn a_manual_stop_keeps_stopped_agents_as_last_sessions() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let workspace = fixture.workspace("work").await;
    signal_stop(&fixture, &workspace.id, "signalled").await;
    dispatch(&fixture).await;
    assert_eq!(queue(&fixture).await.len(), 1);
    fixture
        .agents
        .stop_space_manually(
            &*fixture.daemon,
            &named(&fixture, "work"),
            false,
            QueuedLaunches::Cancel,
        )
        .await
        .unwrap();
    // Nothing restores it, and it holds no slot or cleanup back.
    assert!(queue(&fixture).await.is_empty());
    assert!(!saved(&fixture, "signalled").await);
    let left = fixture.agents.saved(&workspace.id).await.unwrap();
    assert!(!recovery::pending_except(&left, |_| false), "{left:?}");
    let last = fixture.agents.saved_last_session(&"signalled".into()).await;
    assert_eq!(last.map(|last| last.agent), Some("claude".into()));
}

#[tokio::test]
async fn a_last_session_queues_and_takes_a_slot_once_admitted() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let mut entries = Vec::new();
    for name in ["one", "two"] {
        let workspace = fixture.workspace(name).await;
        let execution = ExecutionId::from(format!("{name}-agent"));
        let last = recovery::LastSession {
            narrowing: Default::default(),
            mode: "worker".into(),
            model: Default::default(),
            turn: None,
            execution: execution.clone(),
            agent: "claude".into(),
            session: None,
            moved: false,
            copied: None,
            origin: None,
            stop: None,
            converted: false,
            handoff: None,
        };
        (fixture
            .agents
            .save_last_session(&*fixture.daemon, &workspace.id, last))
        .await
        .unwrap();
        let entry = fixture
            .agents
            .queue_stopped_restore(
                &*fixture.daemon,
                &named(&fixture, name),
                &execution,
                herdr(),
            )
            .await
            .unwrap();
        entries.push(entry);
    }
    // The admitted restore counts as a launch until its agent registers.
    dispatch(&fixture).await;
    dispatch(&fixture).await;
    assert!(started(&entries[0].id));
    assert!(!started(&entries[1].id));
}

#[tokio::test]
async fn a_stop_cancels_an_admitted_restore_before_its_agent_registers() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let workspace = fixture.workspace("work").await;
    stop(&fixture, &workspace.id, "agent", STOPPED).await;
    let entry = fixture
        .agents
        .queue_stopped_restore(
            &*fixture.daemon,
            &named(&fixture, "work"),
            &ExecutionId::from("agent"),
            herdr(),
        )
        .await
        .unwrap();
    dispatch(&fixture).await;
    assert!(
        fixture
            .agents
            .queue_entry_starting(&entry.id)
            .await
            .unwrap()
    );
    // The agent may take over the slot only while its start is admitted.
    drop(fixture.agents.reserve_queue_entry(&entry.id).await.unwrap());
    fixture
        .agents
        .stop_space(
            &*fixture.daemon,
            &named(&fixture, "work"),
            StopRequest::manual(),
        )
        .await
        .unwrap();
    assert!(queue(&fixture).await.is_empty());
    fixture
        .agents
        .reserve_queue_entry(&entry.id)
        .await
        .unwrap_err();
}

#[tokio::test]
async fn a_shutdown_returns_an_admitted_restore_to_the_queue_when_its_agent_registers() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let workspace = fixture.workspace("work").await;
    stop(&fixture, &workspace.id, "agent", STOPPED).await;
    let entry = fixture
        .agents
        .queue_stopped_restore(
            &*fixture.daemon,
            &named(&fixture, "work"),
            &ExecutionId::from("agent"),
            herdr(),
        )
        .await
        .unwrap();
    dispatch(&fixture).await;
    assert!(
        fixture
            .agents
            .queue_entry_starting(&entry.id)
            .await
            .unwrap()
    );
    // The shutdown begins after admission, before the agent registers.
    fixture.agents.suspend_queue(true).await;
    fixture
        .agents
        .reserve_queue_entry(&entry.id)
        .await
        .unwrap_err();
    dispatch(&fixture).await;
    assert_eq!(queue(&fixture).await[0].2, Queued);
    // Once the queue admits again, the restore starts again.
    fixture.agents.suspend_queue(false).await;
    dispatch(&fixture).await;
    drop(fixture.agents.reserve_queue_entry(&entry.id).await.unwrap());
}

#[tokio::test]
async fn a_stop_forgets_a_request_while_a_resume_holds_its_record() {
    let fixture = Fixture::new().await;
    fixture
        .configure("[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false");
    let workspace = fixture.workspace("work").await;
    signal_stop(&fixture, &workspace.id, "agent").await;
    let agent = ExecutionId::from("agent");
    let run = fixture.agents.claims.run().clone();
    let claimed = agent.clone();
    (fixture.agents.store)
        .write(move |tx| crate::saved_agents::rows::claim(tx, &run, &claimed).map(drop))
        .await
        .unwrap();
    fixture
        .agents
        .stop_space(
            &*fixture.daemon,
            &named(&fixture, "work"),
            StopRequest::manual(),
        )
        .await
        .unwrap();
    // The resume fails and keeps the record, yet nothing restores the agent.
    fixture.agents.release_tracked(&agent).await.unwrap();
    dispatch(&fixture).await;
    assert!(queue(&fixture).await.is_empty());
    assert!(saved(&fixture, "agent").await);
}

#[tokio::test]
async fn a_request_whose_record_is_gone_is_forgotten() {
    let fixture = Fixture::new().await;
    fixture
        .configure("[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false");
    let workspace = fixture.workspace("work").await;
    signal_stop(&fixture, &workspace.id, "agent").await;
    // A resume consumed the record before dispatch saw the request.
    restored(&fixture, "agent").await;
    dispatch(&fixture).await;
    assert!(queue(&fixture).await.is_empty());
    assert_eq!(requested(&fixture, &workspace, "agent").await, None);
}

#[tokio::test]
async fn stop_all_selects_running_agents_and_pending_restores() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let running = fixture.workspace("running").await;
    let (_execution, _connection) = connected_agent(&fixture, &running).await;
    let queued = fixture.workspace("queued").await;
    stop(&fixture, &queued.id, "waiting", STOPPED).await;
    fixture
        .agents
        .queue_stopped_restore(
            &*fixture.daemon,
            &named(&fixture, "queued"),
            &ExecutionId::from("waiting"),
            herdr(),
        )
        .await
        .unwrap();
    let requested = fixture.workspace("requested").await;
    signal_stop(&fixture, &requested.id, "agent").await;
    let idle = fixture.workspace("idle").await;
    stop(&fixture, &idle.id, "manual", STOPPED).await;

    let mut targets: Vec<String> = fixture
        .agents
        .stop_targets(&*fixture.daemon, QueuedLaunches::Cancel)
        .await
        .unwrap()
        .into_iter()
        .map(|space| space.name.clone().into())
        .collect();
    targets.sort();
    assert_eq!(targets, ["queued", "requested", "running"]);
}

#[tokio::test]
async fn only_an_open_spaces_restore_request_is_underway() {
    let fixture = Fixture::new().await;
    let open = fixture.workspace("open").await;
    signal_stop(&fixture, &open.id, "open-agent").await;
    let done = fixture.workspace("done").await;
    signal_stop(&fixture, &done.id, "done-agent").await;
    fixture.done(&done.id).await;

    let underway = fixture.agents.restores_underway(&open.id);
    assert_eq!(underway, HashSet::from([ExecutionId::from("open-agent")]));
    let underway = fixture.agents.restores_underway(&done.id);
    assert_eq!(underway, HashSet::new());
}

#[tokio::test]
async fn manual_sleep_after_admission_requeues_a_daemon_restore_at_registration() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 4);
    let loaded = fixture.workspace("loaded").await;
    load_stops(&fixture, &[&loaded]).await;
    publish_recovery(&fixture);
    dispatch(&fixture).await;
    let admitted = entry(&fixture, "loaded-agent").await;
    assert_eq!(admitted.state, Starting);
    fixture
        .agents
        .sleep(
            &*fixture.daemon,
            &SpaceSelector::id(&loaded.id),
            Some(crate::state::Sleep::Manual),
            None,
        )
        .await
        .unwrap();
    let refused = fixture.agents.reserve_queue_entry(&admitted.id).await;
    assert!(refused.is_err());
    assert_eq!(entry(&fixture, "loaded-agent").await.state, Queued);
    publish_recovery(&fixture);
    dispatch(&fixture).await;
    assert_eq!(entry(&fixture, "loaded-agent").await.state, Queued);
}

/// Fill the only slot with a running agent, then stop the agent of a new
/// workspace named `idle` between turns, so that its restore waits for an
/// update. The running agent keeps its slot while the result lives.
async fn asleep_behind_a_full_machine(
    fixture: &Fixture,
) -> (Workspace, (ExecutionId, tokio::sync::watch::Receiver<bool>)) {
    limit_globally(fixture, 1);
    let busy = fixture.workspace("busy").await;
    let running = connected_agent(fixture, &busy).await;
    let idle = fixture.workspace("idle").await;
    signal_stop(fixture, &idle.id, "idle-agent").await;
    stop(fixture, &idle.id, "idle-agent", IDLE).await;
    dispatch(fixture).await;
    (idle, running)
}

/// Each entry's name and position, in the queue's order.
async fn positions(fixture: &Fixture) -> Vec<(String, Option<usize>)> {
    let entries = fixture.agents.queue_entries(&*fixture.daemon).await;
    (entries.unwrap().into_iter())
        .map(|entry| (entry.name.to_string(), entry.position))
        .collect()
}

#[tokio::test]
async fn an_asleep_agents_restore_takes_no_place_in_the_queue() {
    let fixture = Fixture::new().await;
    let _asleep = asleep_behind_a_full_machine(&fixture).await;
    let restore = entry(&fixture, "idle-agent").await;
    assert!(
        restore.waits_for_update() && !restore.listed(),
        "{restore:?}"
    );
    let daemon = &*fixture.daemon;
    let alone = fixture.agents.admission_of(daemon, &restore.id, false);
    assert_eq!(alone.await.unwrap().waiting, 0);

    add(&fixture, "first").await;
    let second = add(&fixture, "second").await;

    assert_eq!(second.waiting, 2);
    assert_eq!(
        positions(&fixture).await,
        [
            ("idle".into(), None),
            ("first".into(), Some(1)),
            ("second".into(), Some(2))
        ]
    );
}

#[tokio::test]
async fn an_update_lists_a_restore_still_held_for_a_slot() {
    let fixture = Fixture::new().await;
    let (idle, _running) = asleep_behind_a_full_machine(&fixture).await;
    add(&fixture, "launch").await;

    fixture
        .recorded
        .updated
        .lock()
        .unwrap()
        .push(idle.id.clone());
    dispatch(&fixture).await;

    let restore = entry(&fixture, "idle-agent").await;
    assert!(
        restore.listed() && restore.held_by() == Some(&HeldBy::MaxHeavyAgents),
        "{restore:?}"
    );
    assert_eq!(
        positions(&fixture).await,
        [("idle".into(), Some(1)), ("launch".into(), Some(2))]
    );
}

#[tokio::test]
async fn an_asleep_agents_restore_starts_by_its_id() {
    let fixture = Fixture::new().await;
    let _asleep = asleep_behind_a_full_machine(&fixture).await;
    let restore = entry(&fixture, "idle-agent").await;
    let daemon = &*fixture.daemon;

    let started = fixture
        .agents
        .queue_start(daemon, restore.id.as_str(), false);

    assert_eq!(started.await.unwrap().state, Starting);
}
