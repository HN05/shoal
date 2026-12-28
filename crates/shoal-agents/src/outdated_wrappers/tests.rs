use shoal_daemon_base::alerts::{NewAlert, Sender};
use shoal_protocol::{alerts::AlertKind, space_names::SpaceSelector};

use super::*;
use crate::{
    executions::StartedExecution,
    model::Workspace,
    protocol::{SubagentChange, VERSION},
    stand_in::{Fixture, background_command},
};

/// A workspace whose agent `name` idles, due a wake, under a wrapper that
/// speaks `protocol`.
async fn idle_agent(
    fixture: &Fixture,
    protocol: u32,
    (name, resumable): (&str, bool),
) -> (Workspace, StartedExecution) {
    let (workspace, execution) = fixture.idle_agent(name, resumable).await;
    (fixture.agents)
        .note_wrapper_protocol(&execution.plan.id, protocol)
        .await;
    (fixture.recorded.updated.lock().unwrap()).push(workspace.id.clone());
    (workspace, execution)
}

const RESTARTS: (&str, bool) = ("codex", true);
const RELAUNCHES: (&str, bool) = ("opencode", false);

async fn sweep(fixture: &Fixture) {
    (fixture.agents)
        .replace_outdated_wrappers(&*fixture.daemon)
        .await;
}

/// Sweeps, and returns whether the agent of `execution` gives way to a new
/// wrapper.
async fn replaces(fixture: &Fixture, execution: &StartedExecution) -> bool {
    sweep(fixture).await;
    !kept(fixture).is_empty() || *execution.stop.borrow()
}

fn failed_wakes(fixture: &Fixture) -> Vec<String> {
    (turn_state::untold_failed_wakes(&fixture.agents.store.state()).into_iter())
        .map(|(_, error)| error)
        .collect()
}

fn kept(fixture: &Fixture) -> Vec<Recorded> {
    record::all(&fixture.agents.store.state()).unwrap()
}

#[tokio::test]
async fn a_due_wake_restarts_the_agent_of_an_outdated_wrapper_once() {
    let fixture = Fixture::new().await;
    let (workspace, execution) = idle_agent(&fixture, VERSION - 1, RESTARTS).await;
    let restart = Recorded {
        space_id: workspace.id.clone(),
        execution: execution.plan.id.clone(),
        restart: AgentRestart {
            wait: true,
            ..Default::default()
        },
        asked_by: None,
        begun: false,
    };
    for _ in 0..2 {
        sweep(&fixture).await;
        assert_eq!(kept(&fixture), std::slice::from_ref(&restart));
    }
    assert!(failed_wakes(&fixture).is_empty());
    // A restart that ended without a new wrapper does not repeat.
    let selector = SpaceSelector::id(&workspace.id);
    (fixture.agents)
        .cancel_restart(&*fixture.daemon, &selector)
        .await
        .unwrap();
    assert!(!replaces(&fixture, &execution).await);
    assert_eq!(failed_wakes(&fixture), [OUTDATED]);
}

#[tokio::test]
async fn an_outdated_wrapper_stays_until_a_wake_is_due() {
    let fixture = Fixture::new().await;
    let (_, execution) = idle_agent(&fixture, VERSION - 1, RESTARTS).await;
    fixture.recorded.updated.lock().unwrap().clear();
    assert!(!replaces(&fixture, &execution).await);
    assert!(failed_wakes(&fixture).is_empty());
}

#[tokio::test]
async fn a_current_wrapper_and_one_that_cannot_resume_stay() {
    let unavailable = ("codex", false);
    let agents = [
        (VERSION, RESTARTS),
        (VERSION, RELAUNCHES),
        (VERSION - 1, unavailable),
    ];
    for (protocol, agent) in agents {
        let fixture = Fixture::new().await;
        let (workspace, execution) = idle_agent(&fixture, protocol, agent).await;
        assert!(
            !replaces(&fixture, &execution).await,
            "{protocol} {agent:?}"
        );
        let outdated = fixture.agents.wrapper_outdated(&workspace.id).await;
        assert_eq!(outdated, protocol != VERSION);
        assert_eq!(!failed_wakes(&fixture).is_empty(), outdated);
        sweep(&fixture).await;
        let logged = crate::failed_wakes::tests::logged(&fixture, &workspace.id).await;
        assert_eq!(logged.len(), usize::from(outdated), "{logged:?}");
    }
}

/// A hook runs the installed release, so it wakes its agent whatever release
/// the wrapper is of.
#[tokio::test]
async fn only_a_wake_the_wrapper_would_make_replaces_it() {
    for (name, resumable, asks) in [
        ("codex", true, Some(false)),
        ("opencode", false, Some(false)),
        ("claude", true, Some(true)),
        ("unknown", true, None),
    ] {
        let fixture = Fixture::new().await;
        let (workspace, execution) = idle_agent(&fixture, VERSION - 1, (name, resumable)).await;
        assert_eq!(
            replaces(&fixture, &execution).await,
            asks.is_some(),
            "{name}"
        );
        let asked: Vec<_> = (asks.into_iter())
            .map(|hooked| {
                (
                    workspace.id.clone(),
                    hooked.then(|| execution.plan.id.clone()),
                )
            })
            .collect();
        assert_eq!(
            *fixture.recorded.wakes_asked.lock().unwrap(),
            asked,
            "{name}"
        );
    }
}

#[tokio::test]
async fn an_agent_only_a_launch_resumes_sleeps_for_the_queue_to_restore_it() {
    let fixture = Fixture::new().await;
    let (_, execution) = idle_agent(&fixture, VERSION - 1, RELAUNCHES).await;
    sweep(&fixture).await;
    assert!(*execution.stop.borrow());
    let stop = fixture.agents.agent_overload(&execution.plan.id).await;
    assert_eq!(stop, Some(Protection::idle(EndCause::IdleSleep)));
    assert!(kept(&fixture).is_empty());
}

#[tokio::test]
async fn an_agent_whose_background_command_runs_is_replaced_once_it_ends() {
    for agent in [RESTARTS, RELAUNCHES] {
        let fixture = Fixture::new().await;
        let (_, execution) = idle_agent(&fixture, VERSION - 1, agent).await;
        let mut command = background_command(&execution.plan.id);
        assert!(!replaces(&fixture, &execution).await, "{agent:?}");
        assert_eq!(failed_wakes(&fixture), [OUTDATED]);

        command.kill().await.unwrap();
        command.wait().await.unwrap();
        assert!(replaces(&fixture, &execution).await, "{agent:?}");
    }
}

#[tokio::test]
async fn an_agent_whose_subagent_runs_keeps_its_wrapper() {
    for agent in [RESTARTS, RELAUNCHES] {
        let fixture = Fixture::new().await;
        let (workspace, execution) = idle_agent(&fixture, VERSION - 1, agent).await;
        let started = SubagentChange::Started {
            agent_id: "a1".into(),
        };
        let (space, id) = (SpaceSelector::id(&workspace.id), execution.plan.id.clone());
        (fixture.agents)
            .report_subagent(&*fixture.daemon, &space, Some(id), started, UnixTime::now())
            .await
            .unwrap();
        assert!(!replaces(&fixture, &execution).await, "{agent:?}");
    }
}

#[tokio::test]
async fn a_wrapper_that_continued_from_the_installed_release_is_current() {
    let fixture = Fixture::new().await;
    let (_, execution) = idle_agent(&fixture, VERSION - 1, RESTARTS).await;
    (fixture.agents)
        .note_wrapper_protocol(&execution.plan.id, VERSION)
        .await;
    assert!(!replaces(&fixture, &execution).await);
}

#[tokio::test]
async fn an_agent_the_user_may_type_to_restarts_once_they_message_it() {
    let fixture = Fixture::new().await;
    let (workspace, execution) = idle_agent(&fixture, VERSION - 1, RESTARTS).await;
    (fixture.agents)
        .record_interaction(&workspace.id, UnixTime::now())
        .await
        .unwrap();
    assert!(!replaces(&fixture, &execution).await);
    assert!(failed_wakes(&fixture).is_empty());

    let (id, records) = (workspace.id.clone(), fixture.agents.records.clone());
    let alert = NewAlert {
        sender: Sender::User,
        wakes: true,
        ..NewAlert::shoal(AlertKind::Message, Default::default(), "Continue".into())
    };
    (fixture.agents.store)
        .write(move |tx| messages::queue_in(tx, &*records, &id, &alert).map(drop))
        .await
        .unwrap();
    assert!(replaces(&fixture, &execution).await);
}
