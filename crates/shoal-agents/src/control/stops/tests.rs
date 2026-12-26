use crate::control::AdmittedRestore;
use crate::control::Protection;
use crate::control::ProtectionExt;
use crate::control::stops::*;
use crate::executions::ExecutionKind;
use crate::executions::StartedExecution;
use crate::executions::StopRequest;
use crate::queue::Grant;
use crate::stand_in::Fixture;
use crate::state::AgentState;
use shoal_daemon_base::callers::Caller;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::test_support::refusals::Refusal;
use std::sync::Arc;

/// A tracked idle agent that can resume, in a new workspace.
async fn idle_agent(fixture: &Arc<Fixture>) -> StartedExecution {
    let workspace = fixture.workspace("agent").await;
    let execution = fixture
        .agents
        .begin_execution(
            &*fixture.daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    fixture
        .agents
        .track_agent(
            &*fixture.daemon,
            &execution.plan.id,
            &shoal_protocol::executions::TrackedAgent::named("claude"),
            &workspace.id,
            &workspace.name,
            true,
            std::time::Duration::ZERO,
        )
        .await;
    fixture
        .agents
        .set_agent_state(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace.id),
            AgentState::Idle,
            Some(execution.plan.id.clone()),
            None,
        )
        .await
        .unwrap();
    execution
}

/// The stop the store records for execution `id`.
async fn recorded(fixture: &Arc<Fixture>, id: &ExecutionId) -> Option<Protection> {
    get(&fixture.agents.store.state(), id)
}

/// Make the store refuse every change to a record of `kinds`, as a full
/// disk refuses a write.
async fn refuse_records(fixture: &Fixture, kinds: &'static [&'static str]) {
    (Refusal::of(kinds, "disk full").impose_in(&fixture.agents.store))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_protection_stop_is_recorded_until_the_agent_runs_again() {
    let fixture = Arc::new(Fixture::new().await);
    let execution = idle_agent(&fixture).await;
    let id = &execution.plan.id;
    assert!(
        fixture
            .agents
            .stop_for_overload(
                &*fixture.daemon,
                crate::overload::Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE)
            )
            .await
    );
    assert!(*execution.stop.borrow());
    let stop = recorded(&fixture, id).await.unwrap();
    assert_eq!(
        stop.cause,
        crate::overload::Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE).cause()
    );
    assert_eq!(fixture.agents.agent_overload(id).await, Some(stop));
    // The recorded stop refuses another.
    let restart = fixture
        .agents
        .restart_agent(&*fixture.daemon, id, true, None)
        .await
        .unwrap_err();
    assert!(restart.to_string().contains("is stopped"), "{restart:#}");

    assert!(
        fixture
            .agents
            .resume_agent_execution(&*fixture.daemon, id, None)
            .await
            .unwrap()
    );
    assert!(!*execution.stop.borrow());
    assert_eq!(recorded(&fixture, id).await, None);
}

fn load() -> Protection {
    Protection::load(crate::overload::Pressure::Memory(
        shoal_protocol::test_support::pressure::IN_USE,
    ))
}

fn critical_disk() -> Protection {
    Protection {
        cause: shoal_protocol::agent_ends::EndCause::DiskSpace {
            path: "/state".into(),
            free_bytes: 0,
            stop_gib: 2,
            resume_gib: 5,
        },
        between_turns: false,
    }
}

/// Record the alert of the stop of `id` for `protection`, as its pause
/// does: whether no pause recorded it before.
async fn record_alert_of(fixture: &Fixture, id: &ExecutionId, protection: &Protection) -> bool {
    let (id, protection) = (id.clone(), protection.clone());
    let recorded = (fixture.agents.store).write(move |tx| Ok(record_alert(tx, &id, &protection)));
    recorded.await.unwrap()
}

#[tokio::test]
async fn a_reattached_wrappers_stop_keeps_its_recorded_alert() {
    let fixture = Arc::new(Fixture::new().await);
    let id = idle_agent(&fixture).await.plan.id;
    let agents = &fixture.agents;
    assert!(agents.record_agent_stop(&id, &load(), None).await.unwrap());
    assert!(record_alert_of(&fixture, &id, &load()).await);
    agents
        .await_agent_restore(&*fixture.daemon, &id, load())
        .await;

    assert!(!record_alert_of(&fixture, &id, &load()).await);
}

#[tokio::test]
async fn a_disk_stop_its_pause_recorded_first_is_the_protection_stop() {
    let fixture = Arc::new(Fixture::new().await);
    let id = idle_agent(&fixture).await.plan.id;
    let agents = &fixture.agents;
    assert!(record_alert_of(&fixture, &id, &critical_disk()).await);
    assert_eq!(recorded(&fixture, &id).await, Some(critical_disk()));

    assert!(!agents.record_agent_stop(&id, &load(), None).await.unwrap());
    let mut reading = critical_disk();
    if let shoal_protocol::agent_ends::EndCause::DiskSpace { free_bytes, .. } = &mut reading.cause {
        *free_bytes = 1 << 20;
    }
    assert!(agents.record_agent_stop(&id, &reading, None).await.unwrap());
    assert_eq!(recorded(&fixture, &id).await, Some(reading.clone()));
    assert!(!record_alert_of(&fixture, &id, &reading).await);
}

#[tokio::test]
async fn a_stop_request_cancels_the_recorded_stop() {
    let fixture = Arc::new(Fixture::new().await);
    let execution = idle_agent(&fixture).await;
    let id = &execution.plan.id;
    assert!(
        fixture
            .agents
            .stop_for_overload(
                &*fixture.daemon,
                crate::overload::Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE)
            )
            .await
    );
    let connections = fixture.agents.executions().connections().await;
    let request = StopRequest::queue_cancel();
    assert!(
        (fixture
            .agents
            .request_stop(&*fixture.daemon, &connections, id, &request))
        .await
        .unwrap()
    );
    drop(connections);
    // A daemon shutdown leaves the record for the next daemon, which the
    // wrapper tells whether its restore still waits.
    assert!(recorded(&fixture, id).await.is_some());
    assert_eq!(fixture.agents.agent_overload(id).await, None);
}

/// An update waits from a protection stop until the agent's wrapper paused
/// it, which the stop's handoff shows while its wrapper is connected.
#[tokio::test]
async fn a_stop_its_wrapper_has_not_paused_for_holds_an_exit_back() {
    let fixture = Arc::new(Fixture::new().await);
    let execution = idle_agent(&fixture).await;
    let cut_off = || fixture.agents.spaces_an_exit_cuts_off();
    assert!(cut_off().await.unwrap().is_empty());
    assert!(
        fixture
            .agents
            .stop_for_overload(
                &*fixture.daemon,
                crate::overload::Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE)
            )
            .await
    );
    let (space, _) = (fixture.agents.saved_of(&execution.plan.id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(cut_off().await.unwrap(), [space].into_iter().collect());
}

#[tokio::test]
async fn a_stop_that_loses_leaves_the_winners_handoff() {
    let fixture = Arc::new(Fixture::new().await);
    let execution = idle_agent(&fixture).await;
    let id = &execution.plan.id;
    assert!(
        fixture
            .agents
            .stop_for_overload(
                &*fixture.daemon,
                crate::overload::Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE)
            )
            .await
    );
    let lost = fixture
        .agents
        .protect(&*fixture.daemon, id, &Protection::restart(), None, None)
        .await;
    assert!(lost.is_none());
    let record = fixture.agents.saved_record(id).await.unwrap();
    assert_eq!(
        record.cause,
        Some(
            crate::overload::Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE)
                .cause()
        )
    );
}

#[tokio::test]
async fn a_resume_after_a_stop_request_leaves_the_agent_stopped() {
    let fixture = Arc::new(Fixture::new().await);
    let execution = idle_agent(&fixture).await;
    let id = &execution.plan.id;
    assert!(
        fixture
            .agents
            .stop_for_overload(
                &*fixture.daemon,
                crate::overload::Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE)
            )
            .await
    );
    let connections = fixture.agents.executions().connections().await;
    let request = StopRequest::queue_cancel();
    assert!(
        (fixture
            .agents
            .request_stop(&*fixture.daemon, &connections, id, &request))
        .await
        .unwrap()
    );
    drop(connections);
    assert!(
        !fixture
            .agents
            .resume_agent_execution(&*fixture.daemon, id, None)
            .await
            .unwrap()
    );
    // The stop the wait holds yields to the request too.
    assert!(
        !fixture
            .agents
            .resume_agent_execution(&*fixture.daemon, id, Some(admitted(load())))
            .await
            .unwrap()
    );
    assert!(*execution.stop.borrow());
}

/// The admission of a restore whose wrapper waited out `protection`.
fn admitted(protection: Protection) -> AdmittedRestore {
    AdmittedRestore {
        grant: Grant::Queue,
        protection,
    }
}

#[tokio::test]
async fn an_admitted_restore_resumes_after_the_stop_its_wait_holds_without_a_record() {
    let fixture = Arc::new(Fixture::new().await);
    let execution = idle_agent(&fixture).await;
    let id = &execution.plan.id;
    assert!(
        fixture
            .agents
            .stop_for_overload(
                &*fixture.daemon,
                crate::overload::Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE)
            )
            .await
    );
    // An idle stop that loses to the disk signal forgets the record.
    fixture.agents.forget_agent_stop(id).await;
    assert_eq!(recorded(&fixture, id).await, None);
    assert!(
        fixture
            .agents
            .resume_agent_execution(&*fixture.daemon, id, Some(admitted(critical_disk())))
            .await
            .unwrap()
    );
    assert!(!*execution.stop.borrow());
}

#[tokio::test]
async fn a_disk_stop_the_store_cannot_record_leaves_the_agent_to_the_signal() {
    let fixture = Arc::new(Fixture::new().await);
    let execution = idle_agent(&fixture).await;
    let id = &execution.plan.id;
    fixture.agents.agent_queue.signal_disk_stop(critical_disk());
    refuse_records(&fixture, &["agent_stops"]).await;
    let stopped = (fixture.agents)
        .stop_agents_for_disk_space(&*fixture.daemon, &critical_disk())
        .await;
    assert_eq!(
        stopped.iter().map(|agent| &agent.id).collect::<Vec<_>>(),
        [id]
    );
    // No stop request cancels the restore the signal's pause waits for.
    assert!(!*execution.stop.borrow());
    assert_eq!(fixture.agents.stop_request(id).await, None);
    assert!(fixture.agents.restore_awaited(id, &critical_disk()).await);
}

#[tokio::test]
async fn a_load_stop_the_store_cannot_record_still_stops_the_agent() {
    let fixture = Arc::new(Fixture::new().await);
    let execution = idle_agent(&fixture).await;
    let id = &execution.plan.id;
    // The store refuses every stop record, as on a full disk.
    refuse_records(&fixture, &["agent_stops"]).await;
    assert!(
        fixture
            .agents
            .stop_for_overload(
                &*fixture.daemon,
                crate::overload::Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE)
            )
            .await
    );
    assert!(*execution.stop.borrow());
    let request = fixture.agents.stop_request(id).await.unwrap();
    assert_eq!(request.save, crate::executions::Save::Everything);
}

#[tokio::test]
async fn a_load_stop_the_store_cannot_record_at_all_still_stops_the_agent() {
    let fixture = Arc::new(Fixture::new().await);
    let execution = idle_agent(&fixture).await;
    let id = &execution.plan.id;
    // The store refuses the stop's record and its request, as on a full
    // disk.
    refuse_records(&fixture, &["agent_stops", "execution_stop_requests"]).await;
    assert!(
        fixture
            .agents
            .stop_for_overload(
                &*fixture.daemon,
                crate::overload::Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE)
            )
            .await
    );
    assert!(*execution.stop.borrow());
    let request = fixture.agents.stop_request(id).await.unwrap();
    assert_eq!(request.save, crate::executions::Save::Everything);
}

#[tokio::test]
async fn a_stop_recorded_beside_a_restart_leaves_the_restart_its_stop() {
    let fixture = Arc::new(Fixture::new().await);
    let execution = idle_agent(&fixture).await;
    let id = &execution.plan.id;
    // A restart signals the wrapper, then a protection stop commits its
    // record before its delivery finds the restart.
    let space = (fixture.agents.executions())
        .with_agent(id, |agent| agent.workspace_id.clone())
        .await
        .unwrap();
    let begun = id.clone();
    let _ = (fixture.agents.store)
        .write(move |tx| crate::restarts::record::reattached(tx, &space, &begun))
        .await
        .unwrap();
    let protection = Protection::load(crate::overload::Pressure::Memory(
        shoal_protocol::test_support::pressure::IN_USE,
    ));
    assert!(
        fixture
            .agents
            .record_agent_stop(id, &protection, None)
            .await
            .unwrap()
    );
    assert_eq!(fixture.agents.agent_overload(id).await, None);
    assert!(fixture.agents.restart_requested(id).await);
}

/// Stops as their rows keep them: the floor's load stop between turns, and
/// one of each cause.
pub(super) fn samples() -> Vec<StoredStop> {
    let mut samples = vec![StoredStop {
        execution_id: "agent".into(),
        cause: EndCause::Pressure {
            load: shoal_protocol::agent_ends::Load::Memory,
            reading: None,
        },
        between_turns: true,
        alerted: true,
    }];
    let causes = shoal_protocol::test_support::end_causes::samples();
    let stops = causes
        .into_iter()
        .enumerate()
        .map(|(at, cause)| StoredStop {
            execution_id: format!("cause-{at}").into(),
            cause,
            between_turns: false,
            alerted: false,
        });
    samples.extend(stops);
    samples
}
