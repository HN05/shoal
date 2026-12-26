use crate::stand_in::Fixture;
use crate::state::AgentState;
use shoal_protocol::space_names::SpaceSelector;

use super::*;

mod stopping;

/// A process waiting in a group of its own, marked as `execution`'s when
/// given. It runs this test binary, whose environment the scan can read where
/// a system binary's may be hidden.
fn background_process(execution: Option<&str>) -> tokio::process::Child {
    let mut command = shoal_core::test_support::marked_child();
    command.env_clear().env("SHOAL_TEST_PROCESS", "1");
    if let Some(execution) = execution {
        command.env(crate::env::EXECUTION_ID, execution);
    }
    shoal_core::test_support::spawn_marked_child(command.process_group(0))
}

/// The reattachment of the execution `started`, whose wrapper is this
/// process, naming that process as its child.
fn reattach(started: &StartedExecution, wrapper: &process::Identity) -> Reattach {
    Reattach {
        narrowing: Default::default(),
        mode: None,
        model: Default::default(),
        execution: started.plan.id.clone(),
        wrapper: wrapper.clone(),
        child: Some(wrapper.clone()),
        group_id: wrapper.pid,
        scope_token: started.plan.scope_token.clone(),
        agent: None,
        recover: false,
        running_ms: 0,
        awaiting_restore: None,
        between_runs: false,
        reports_status: false,
        space_number: None,
    }
}

/// A demo's wrapper between runs names its exited child, which the daemon
/// may already have forgotten when it went away before answering.
#[tokio::test]
async fn a_wrapper_between_runs_reattaches_after_its_child_was_forgotten() {
    let fixture = Fixture::new().await;
    let daemon = &*fixture.daemon;
    let workspace = fixture.workspace("execution").await;
    let wrapper = process::capture(std::process::id()).unwrap().unwrap();
    let started = (fixture.agents)
        .begin_execution(
            daemon,
            workspace.id.as_str(),
            Some(wrapper.clone()),
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let id = started.plan.id.clone();
    let request = reattach(&started, &wrapper);
    drop(started);
    fixture.agents.detach_execution(&*fixture.daemon, &id).await;
    // The daemon released the exited child, then went away before answering.
    let forget = id.clone();
    (fixture.agents.store)
        .write(move |db| {
            crate::executions::records::update(db, &forget, |record| {
                record.child = None;
                record.group_id = None;
            });
            Ok(())
        })
        .await
        .unwrap();
    let refused = (fixture.agents.reattach_execution(daemon, &request)).await;
    assert!(
        matches!(refused, Err(ReattachFailure::Refused(_))),
        "{refused:?}"
    );
    let between_runs = Reattach {
        between_runs: true,
        ..request
    };
    let reattached = (fixture.agents.reattach_execution(daemon, &between_runs))
        .await
        .unwrap();
    assert_eq!(&reattached.space.id, &workspace.id);
}

#[tokio::test]
async fn setup_executions_cannot_reattach() {
    let fixture = Fixture::new().await;
    let daemon = &*fixture.daemon;
    let workspace = fixture.workspace("execution").await;
    // Copying ignored files is a setup of its own.
    let configured = "setup.copy_ignored = true\n";
    fixture.configure_repository(workspace.repository_id(), configured);
    let wrapper = process::capture(std::process::id()).unwrap().unwrap();
    let started = (fixture.agents)
        .begin_execution(
            daemon,
            workspace.id.as_str(),
            Some(wrapper.clone()),
            ExecutionKind::Setup,
            Caller::root(),
        )
        .await
        .unwrap();
    fixture
        .agents
        .detach_execution(&*fixture.daemon, &started.plan.id)
        .await;
    let request = Reattach {
        child: None,
        ..reattach(&started, &wrapper)
    };
    let refused = (fixture.agents.reattach_execution(daemon, &request)).await;
    assert!(
        matches!(refused, Err(ReattachFailure::Refused(_))),
        "{refused:?}"
    );
}

/// The turn the record of an idle agent keeps once its exit stops a
/// command it started, which runs `background` work of its own.
async fn turn_kept_after_exit(background: bool) -> Option<AgentState> {
    let fixture = Fixture::new().await;
    let daemon = &*fixture.daemon;
    let workspace = fixture.workspace("execution").await;
    let started = (fixture.agents)
        .begin_execution(
            daemon,
            workspace.id.as_str(),
            process::capture(std::process::id()).unwrap(),
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let id = started.plan.id;
    let selector = SpaceSelector::id(&workspace.id);
    (fixture.agents)
        .set_agent_state(daemon, &selector, AgentState::Idle, Some(id.clone()), None)
        .await
        .unwrap();
    // A signal stop saved the agent, which leaves a background command
    // it started running in a process group of its own.
    let agent = shoal_protocol::executions::TrackedAgent::named("claude");
    (fixture
        .agents
        .seed_stopping(&*fixture.daemon, &workspace.id, &id, &agent))
    .await
    .unwrap();
    let mut command = background_process(background.then_some(id.as_str()));

    // The agent's exit stops that command before the execution ends.
    fixture.agents.stop_exited_processes(daemon, &id).await;
    command.kill().await.unwrap();
    command.wait().await.unwrap();
    (fixture.agents)
        .finish_execution(daemon, id.clone(), ExecutionKind::Command, Some(0))
        .await
        .unwrap();

    fixture.agents.saved_record(&id).await.unwrap().turn
}

#[tokio::test]
async fn an_idle_agent_with_work_outside_its_group_keeps_a_working_turn() {
    assert_eq!(turn_kept_after_exit(true).await, Some(AgentState::Working));
}

#[tokio::test]
async fn an_idle_agent_without_work_outside_its_group_stays_idle() {
    assert_eq!(turn_kept_after_exit(false).await, Some(AgentState::Idle));
}

#[tokio::test]
async fn setup_releases_git_gate_after_registration_and_on_preparation_failure() {
    let fixture = Fixture::new().await;
    let daemon = &*fixture.daemon;
    let workspace = fixture.workspace("worker").await;
    let gate = fixture.agents.gates.git_gate(workspace.repository_id());
    let begin = || {
        (fixture.agents).begin_execution(
            daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Setup,
            Caller::root(),
        )
    };
    // Nothing is set up, so its preparation fails.
    assert!(begin().await.is_err());
    assert!(gate.try_lock().is_ok());
    // Copying ignored files is a setup of its own.
    let configured = "setup.copy_ignored = true\n";
    fixture.configure_repository(workspace.repository_id(), configured);
    let started = begin().await.unwrap();
    assert!(gate.try_lock().is_ok(), "setup only locks registration");
    (fixture.agents)
        .finish_execution(
            daemon,
            started.plan.id.clone(),
            ExecutionKind::Setup,
            Some(0),
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn a_forgotten_execution_tells_the_demos_it_ends() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("demo").await;
    let id = workspace.id.clone();
    (fixture.agents.store)
        .write(move |db| {
            let state = crate::state::ExecutionState::Unknown;
            shoal_store::test_support::seeds::bare_execution(db, "unrun", &id, state)
        })
        .await
        .unwrap();
    let execution = ExecutionId::from("unrun");
    (fixture.agents)
        .forget_execution(&*fixture.daemon, &execution)
        .await
        .unwrap();
    let ended = fixture
        .recorded
        .demo_executions_ended
        .lock()
        .unwrap()
        .clone();
    assert_eq!(ended, [execution]);
}

/// An agent tracked in its execution wakes what watches this machine's
/// agents, such as the hub's measurement of its capacity; registering the
/// execution alone does not.
#[tokio::test]
async fn a_tracked_agent_wakes_what_watches_agents() {
    let fixture = Fixture::new().await;
    let daemon = &*fixture.daemon;
    let workspace = fixture.workspace("execution").await;
    let agents = fixture.agents.signals.watch_agents();
    let started = (fixture.agents)
        .begin_agent_execution(daemon, workspace.id.as_str())
        .await
        .unwrap();
    assert!(!agents.has_changed().unwrap());
    (fixture.agents)
        .track_agent(
            daemon,
            &started.plan.id,
            &shoal_protocol::executions::TrackedAgent::named("claude"),
            &workspace.id,
            &workspace.name,
            false,
            std::time::Duration::ZERO,
        )
        .await;
    assert!(agents.has_changed().unwrap());
}
