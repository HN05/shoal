use shoal_daemon_base::alerts::AlertKind;
use shoal_ids::space_ids::SpaceId;

use super::*;
use crate::control::ProtectionExt as _;
use crate::execution_connection::ExecutionContext;
use crate::execution_connection::registration::register;
use crate::execution_connection::tests::context;
use crate::overload::Pressure;
use crate::protocol::SubagentChange;
use crate::stand_in::{Fixture, background_command};
use crate::state::AgentState;
use crate::time::UnixTime;
use shoal_protocol::sleep::WakeTimer;
use shoal_protocol::space_names::SpaceSelector;

/// A fixture with a workspace whose agent's wrapper registered, its tool
/// resuming sessions when `resume`.
async fn connected_agent(resume: bool) -> (Fixture, SpaceId, Connected) {
    let fixture = Fixture::new().await;
    let space = fixture.workspace("work").await.id;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    agents.end_executions(daemon, &space).await;
    let context = ExecutionContext {
        recover: resume,
        ..context(&space, Some("claude"))
    };
    let execution = register(agents, daemon, context)
        .await
        .map_err(|refusal| format!("{refusal:?}"))
        .unwrap()
        .execution;
    (fixture, space, execution)
}

fn load() -> Protection {
    Protection::load(Pressure::Memory(
        shoal_protocol::test_support::pressure::IN_USE,
    ))
}

/// Record the stop of `execution`'s agent for `protection`, as protection
/// does before it delivers it.
async fn record_stop(fixture: &Fixture, execution: &Connected, protection: &Protection) {
    let recorded = fixture
        .agents
        .record_agent_stop(&execution.id, protection, None);
    assert!(recorded.await.unwrap());
}

async fn record_load_stop(fixture: &Fixture, execution: &Connected) {
    record_stop(fixture, execution, &load()).await;
}

/// The wrapper of `execution` reports that its agent paused for load.
async fn pause(fixture: &Fixture, execution: &Connected) {
    let paused = RecordedPause {
        reported: None,
        ended: None,
        sent: Some(load().cause),
    };
    record_pause(&fixture.agents, &*fixture.daemon, execution, paused).await;
}

/// The messages of the `AgentStopped` alerts the store records about `space`.
fn stopped_alerts(fixture: &Fixture, space: &SpaceId) -> Vec<String> {
    (fixture.user_alerts().into_iter())
        .filter(|(kind, about, _)| {
            *kind == AlertKind::AgentStopped && about.as_ref() == Some(space)
        })
        .map(|(_, _, message)| message)
        .collect()
}

/// The one `AgentStopped` alert about `space`.
fn stopped_alert(fixture: &Fixture, space: &SpaceId) -> String {
    let stopped = stopped_alerts(fixture, space);
    assert_eq!(stopped.len(), 1, "{stopped:?}");
    stopped.into_iter().next().unwrap()
}

#[tokio::test]
async fn a_protection_stops_pause_commits_its_alert_once() {
    let (fixture, space, execution) = connected_agent(true).await;
    record_load_stop(&fixture, &execution).await;
    pause(&fixture, &execution).await;
    // A wrapper that reattached to the next daemon reports its pause again.
    pause(&fixture, &execution).await;

    let alert = stopped_alert(&fixture, &space);
    assert!(alert.contains("automatic session restore waits"), "{alert}");
    let news =
        (fixture.user_alerts().into_iter()).filter(|(kind, _, _)| *kind == AlertKind::WorkStopped);
    let news: Vec<_> = news.map(|(_, _, text)| text).collect();
    let [news] = &news[..] else {
        panic!("{news:?}");
    };
    let why = load().cause.to_string();
    assert!(
        news.contains("claude in work (") && news.ends_with(&why),
        "{news}"
    );
}

fn critical_disk() -> Protection {
    Protection {
        cause: EndCause::DiskSpace {
            path: "/state".into(),
            free_bytes: 0,
            stop_gib: 2,
            resume_gib: 5,
        },
        between_turns: false,
    }
}

/// The agent of `execution` reports that it is idle between turns.
async fn idles(fixture: &Fixture, space: &SpaceId, execution: &Connected) {
    let selector = SpaceSelector::id(space);
    let reported = fixture.agents.set_agent_state(
        &*fixture.daemon,
        &selector,
        AgentState::Idle,
        Some(execution.id.clone()),
        None,
    );
    reported.await.unwrap();
}

/// The space `space` waits on its wake timer.
async fn waits(fixture: &Fixture, space: &SpaceId) {
    let (space, timer) = (
        space.clone(),
        WakeTimer {
            at: UnixTime::now(),
            message: None,
        },
    );
    let set =
        (fixture.agents.store).write(move |tx| Ok(crate::wake_timers::set(tx, &space, &timer)));
    let _timer_set = set.await.unwrap();
}

#[tokio::test]
async fn a_disk_stop_alerts_once_with_the_pause_that_precedes_its_record() {
    let (fixture, space, execution) = connected_agent(true).await;
    fixture
        .agents
        .agent_queue()
        .signal_disk_stop(critical_disk());
    pause(&fixture, &execution).await;
    let critical = critical_disk();
    let recorded = (fixture.agents).record_agent_stop(&execution.id, &critical, None);
    assert!(recorded.await.unwrap());
    pause(&fixture, &execution).await;

    let alert = stopped_alert(&fixture, &space);
    assert!(alert.contains("free disk space"), "{alert}");
    assert!(!alert.contains("handoff could not be saved"), "{alert}");
}

#[tokio::test]
async fn a_disk_stop_that_cuts_off_a_subagent_alerts_though_its_space_waits() {
    let (fixture, space, execution) = connected_agent(true).await;
    idles(&fixture, &space, &execution).await;
    let selector = SpaceSelector::id(&space);
    let started = SubagentChange::Started {
        agent_id: "helper".into(),
    };
    let reported = fixture.agents.report_subagent(
        &*fixture.daemon,
        &selector,
        Some(execution.id.clone()),
        started,
        UnixTime::now(),
    );
    reported.await.unwrap();
    waits(&fixture, &space).await;
    fixture
        .agents
        .agent_queue()
        .signal_disk_stop(critical_disk());
    pause(&fixture, &execution).await;

    stopped_alert(&fixture, &space);
}

#[tokio::test]
async fn a_recorded_disk_stop_paused_for_before_its_handoff_names_no_unsaved_handoff() {
    let (fixture, space, execution) = connected_agent(true).await;
    record_stop(&fixture, &execution, &critical_disk()).await;
    fixture
        .agents
        .agent_queue()
        .signal_disk_stop(critical_disk());
    pause(&fixture, &execution).await;

    let alert = stopped_alert(&fixture, &space);
    assert!(!alert.contains("handoff could not be saved"), "{alert}");
}

#[tokio::test]
async fn a_disk_stop_that_cuts_off_a_background_command_alerts_though_its_space_waits() {
    let (fixture, space, execution) = connected_agent(true).await;
    idles(&fixture, &space, &execution).await;
    let mut command = background_command(&execution.id);
    waits(&fixture, &space).await;
    fixture
        .agents
        .agent_queue()
        .signal_disk_stop(critical_disk());
    pause(&fixture, &execution).await;
    command.kill().await.unwrap();
    command.wait().await.unwrap();

    stopped_alert(&fixture, &space);
}

#[tokio::test]
async fn a_disk_stop_of_an_idle_agent_whose_space_waits_alerts_no_one() {
    let (fixture, space, execution) = connected_agent(true).await;
    idles(&fixture, &space, &execution).await;
    waits(&fixture, &space).await;
    fixture
        .agents
        .agent_queue()
        .signal_disk_stop(critical_disk());
    pause(&fixture, &execution).await;

    assert_eq!(stopped_alerts(&fixture, &space), Vec::<String>::new());
}

#[tokio::test]
async fn an_idle_stop_in_a_waiting_space_alerts_no_one() {
    let (fixture, space, execution) = connected_agent(true).await;
    waits(&fixture, &space).await;
    record_stop(&fixture, &execution, &Protection::idle(EndCause::IdleSleep)).await;
    pause(&fixture, &execution).await;

    assert_eq!(stopped_alerts(&fixture, &space), Vec::<String>::new());
}

/// An agent that restored and took no turn counts a message as its first
/// turn's while it runs, and a stop tells of the missed turn and ends that.
#[tokio::test]
async fn an_idle_stop_tells_of_a_turn_its_restore_missed_and_forgets_it() {
    let (fixture, space, execution) = connected_agent(true).await;
    waits(&fixture, &space).await;
    let (id, restored) = (space.clone(), execution.id.clone());
    (fixture.agents.store)
        .write(move |tx| {
            crate::first_turns::restoring(tx, &id, &restored, true);
            Ok(())
        })
        .await
        .unwrap();
    let agents = &fixture.agents;
    assert!(agents.takes_first_turn(&*fixture.daemon, &space).await);

    record_stop(&fixture, &execution, &Protection::idle(EndCause::IdleSleep)).await;
    pause(&fixture, &execution).await;

    let message = stopped_alert(&fixture, &space);
    assert!(message.contains("started no turn"), "{message}");
    assert!(!agents.takes_first_turn(&*fixture.daemon, &space).await);
}

#[tokio::test]
async fn a_stop_in_a_done_space_alerts_no_one() {
    let (fixture, space, execution) = connected_agent(true).await;
    fixture.done(&space).await;
    record_load_stop(&fixture, &execution).await;
    pause(&fixture, &execution).await;

    assert_eq!(stopped_alerts(&fixture, &space), Vec::<String>::new());
}

#[tokio::test]
async fn a_blocked_stop_alerts_no_one() {
    let (fixture, space, execution) = connected_agent(true).await;
    record_stop(&fixture, &execution, &Protection::idle(EndCause::Blocked)).await;
    pause(&fixture, &execution).await;

    assert_eq!(stopped_alerts(&fixture, &space), Vec::<String>::new());
}

#[tokio::test]
async fn a_delivered_stop_alerts_only_once_its_pause_arrives() {
    let (fixture, space, execution) = connected_agent(true).await;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    let protection = load();
    let stopped = agents.protect(daemon, &execution.id, &protection, None, None);
    assert!(stopped.await.is_some());
    assert_eq!(stopped_alerts(&fixture, &space), Vec::<String>::new());

    pause(&fixture, &execution).await;
    stopped_alert(&fixture, &space);
}

#[tokio::test]
async fn a_pause_without_a_protection_stop_alerts_no_one() {
    let (fixture, space, execution) = connected_agent(true).await;
    pause(&fixture, &execution).await;

    assert_eq!(stopped_alerts(&fixture, &space), Vec::<String>::new());
}

#[tokio::test]
async fn a_rolled_back_pause_leaves_its_alert_to_the_next_report() {
    let (fixture, space, execution) = connected_agent(true).await;
    record_load_stop(&fixture, &execution).await;
    let agents = &fixture.agents;
    let first = read_first(agents, &*fixture.daemon, &execution).await;
    let paused = Paused {
        space: execution.space.clone(),
        execution: execution.id.clone(),
        agent: "claude".into(),
        resume: true,
    };
    let written = (agents.store)
        .write(move |tx| -> Result<()> {
            let _ = alert_stop(tx, &first, &paused)?;
            anyhow::bail!("forced rollback")
        })
        .await;
    assert!(written.is_err());
    assert_eq!(stopped_alerts(&fixture, &space), Vec::<String>::new());

    pause(&fixture, &execution).await;
    stopped_alert(&fixture, &space);
}

#[tokio::test]
async fn a_stop_without_a_resume_command_tells_how_to_configure_one() {
    let (fixture, space, execution) = connected_agent(false).await;
    record_load_stop(&fixture, &execution).await;
    pause(&fixture, &execution).await;

    let alert = stopped_alert(&fixture, &space);
    assert!(alert.contains("resume_command"), "{alert}");
}

#[tokio::test]
async fn a_load_stop_names_disabled_recovery() {
    let (fixture, space, execution) = connected_agent(true).await;
    fixture.configure("[machine.overload.recovery]\nenabled = false\n");
    record_load_stop(&fixture, &execution).await;
    pause(&fixture, &execution).await;

    let alert = stopped_alert(&fixture, &space);
    assert!(alert.contains("recovery disabled"), "{alert}");
}

#[tokio::test]
async fn a_stop_the_store_could_not_record_alerts_with_its_pause() {
    let (fixture, space, execution) = connected_agent(true).await;
    let request = StopRequest::unrecorded(&load().cause);
    (fixture.agents.executions)
        .with_agent(&execution.id, |agent| agent.unrecorded_stop = Some(request))
        .await
        .unwrap();
    pause(&fixture, &execution).await;

    let alert = stopped_alert(&fixture, &space);
    assert!(alert.contains("could not be recorded"), "{alert}");
}
