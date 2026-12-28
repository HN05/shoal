//! A daemon restart in the middle of an execution's stop or completion,
//! which the next daemon resumes from the execution's record.
use super::*;
use crate::daemon::executions::{StartedExecution, StopRequest};
use crate::daemon::test_support::overload::{executions, restart};
use crate::model::ExecutionPlan;
use crate::model::Workspace;
use crate::process::identity::Identity;
use crate::state::ExecutionState;
use shoal_core::test_support::stalls::guard;
use shoal_protocol::agent_ends::EndCause;

/// A command that runs in a new workspace, with this test's process as its
/// wrapper and a child that already exited, which the daemon asked to stop
/// for `shoal stop`. Returns its child too.
async fn stopping(
    manager: &Manager,
    root: &std::path::Path,
) -> (Workspace, ExecutionPlan, Identity) {
    let (workspace, started, child) = running(manager, root).await;
    let connections = manager.agents.executions().connections().await;
    let request = StopRequest::manual();
    let asked = (manager.agents).request_stop(manager, &connections, &started.plan.id, &request);
    assert!(asked.await.unwrap());
    drop(connections);
    (workspace, started.plan, child)
}

/// A command that runs in a new workspace, with this test's process as its
/// wrapper and a child that already exited. Its wrapper stays connected
/// while the caller keeps its stop channel. Returns its child too.
pub(super) async fn running(
    manager: &Manager,
    root: &std::path::Path,
) -> (Workspace, StartedExecution, Identity) {
    let path = repository(root, "repo");
    let repo = (manager.repositories)
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "stopping".into(), None, None, None)
        .await
        .unwrap();
    let wrapper = own_process();
    let child = exited_child().await;
    let started = manager
        .agents
        .begin_execution(
            manager,
            workspace.id.as_str(),
            Some(wrapper.clone()),
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    (manager.agents)
        .record_execution_child(started.plan.id.clone(), Some(child.clone()), child.pid)
        .await
        .unwrap();
    (workspace, started, child)
}

/// The identity of a process in a group of its own that has exited, which
/// leaves its execution nothing to stop or verify.
pub(super) async fn exited_child() -> Identity {
    let mut child = tokio::process::Command::new("sleep")
        .arg("60")
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let identity = crate::process::identity::capture(child.id().unwrap())
        .unwrap()
        .unwrap();
    child.kill().await.unwrap();
    child.wait().await.unwrap();
    identity
}

fn own_process() -> Identity {
    crate::process::identity::capture(std::process::id())
        .unwrap()
        .unwrap()
}

/// The state the daemon records for the execution `id` of `workspace`.
async fn state(manager: &Manager, workspace: &Workspace, plan: &ExecutionPlan) -> ExecutionState {
    let recorded = executions(manager, workspace).await;
    let execution = recorded.iter().find(|execution| execution.id == plan.id);
    execution.expect("the execution is recorded").state
}

/// Reattach this test's process as the wrapper of `plan`, whose child is
/// `child`, running `agent` when it names one, to `manager`, returning the
/// wrapper's side of the connection and its task.
async fn reattached(
    manager: &Arc<Manager>,
    plan: &ExecutionPlan,
    child: &Identity,
    agent: Option<&str>,
) -> (BufReader<UnixStream>, tokio::task::JoinHandle<Result<()>>) {
    reattached_speaking(manager, plan, child, agent, false, crate::protocol::VERSION).await
}

/// [`reattached`], as a wrapper that speaks `protocol` and restores its agent
/// when it may `recover`.
pub(super) async fn reattached_speaking(
    manager: &Arc<Manager>,
    plan: &ExecutionPlan,
    child: &Identity,
    agent: Option<&str>,
    recover: bool,
    protocol: u32,
) -> (BufReader<UnixStream>, tokio::task::JoinHandle<Result<()>>) {
    let wrapper = own_process();
    let (client, server) = UnixStream::pair().unwrap();
    let reattaching = tokio::spawn(reattach(
        server,
        crate::protocol::Envelope { protocol, id: 7 },
        manager.agents.clone(),
        manager.clone(),
        Reattach {
            narrowing: Default::default(),
            mode: None,
            model: Default::default(),
            execution: plan.id.clone(),
            wrapper: wrapper.clone(),
            child: Some(child.clone()),
            group_id: child.pid,
            scope_token: plan.scope_token.clone(),
            agent: agent.map(Into::into),
            recover,
            running_ms: 0,
            awaiting_restore: None,
            between_runs: false,
            reports_status: false,
            space_number: None,
        },
        manager.gates.owned_operation().await,
    ));
    let mut wrapper_side = BufReader::new(client);
    let response: Response = read(&mut wrapper_side).await;
    assert!(matches!(response.body, Body::Ok), "{:?}", response.body);
    (wrapper_side, reattaching)
}

/// Report the command's exit, as a wrapper does again to a new daemon,
/// and read the daemon's acknowledgement, past a stop the wrapper ignores
/// once it reported its exit.
async fn report_exit(wrapper_side: &mut BufReader<UnixStream>) {
    let finished = ExecutionEvent::Finished {
        exit_code: 0,
        error: None,
        memory: None,
    };
    protocol::write(wrapper_side.get_mut(), &finished)
        .await
        .unwrap();
    loop {
        match read(wrapper_side).await {
            Control::Finished { .. } => break,
            Control::ProgramStatus { .. } | Control::Pause { .. } => {}
            control => panic!("expected the execution to finish, got {control:?}"),
        }
    }
}

#[tokio::test]
async fn a_daemon_restart_while_stopping_resumes_the_recorded_stop() {
    let (root, manager) = manager().await;
    let (workspace, plan, child) = stopping(&manager, root.path()).await;
    assert_eq!(
        state(&manager, &workspace, &plan).await,
        ExecutionState::Stopping
    );

    let reopened = restart(&manager).await;
    assert_eq!(
        state(&reopened, &workspace, &plan).await,
        ExecutionState::Unknown
    );
    let (mut wrapper_side, reattaching) = reattached(&reopened, &plan, &child, None).await;

    // The new daemon asks the wrapper again for the stop `shoal stop` asked.
    match read(&mut wrapper_side).await {
        Control::Pause { cause, .. } => assert_eq!(cause, StopRequest::manual().cause),
        control => panic!("expected the recorded stop, got {control:?}"),
    }
    assert_eq!(
        state(&reopened, &workspace, &plan).await,
        ExecutionState::Stopping
    );
    report_exit(&mut wrapper_side).await;
    guard("the reattachment", reattaching)
        .await
        .unwrap()
        .unwrap();
    assert!(executions(&reopened, &workspace).await.is_empty());
}

/// The kind of each agent end recorded for `workspace`, with its cause.
async fn agent_ends(manager: &Manager, workspace: &Workspace) -> Vec<(String, serde_json::Value)> {
    let id = workspace.id.clone();
    (manager.store)
        .read(move |db| {
            let rows = shoal_store::test_support::journal::records(db, &id)?.into_iter();
            Ok(rows
                .filter(|(kind, _)| matches!(kind.as_str(), "agent_stopped" | "agent_exited"))
                .map(|(kind, record)| (kind, record["agent"]["cause"].clone()))
                .collect())
        })
        .await
        .unwrap()
}

/// Save the stopped agent of `plan` in `workspace`, as its wrapper does
/// when it pauses for a stop with `cause`.
async fn saved_for_stop(
    manager: &Manager,
    workspace: &Workspace,
    plan: &ExecutionPlan,
    cause: &EndCause,
) {
    use crate::execution::recovery::{self, RecordExt};
    let agent = TrackedAgent::named("claude");
    let stage = shoal_protocol::executions::Stage::Stopped;
    let record = recovery::Record::new(&agent, Some(cause), stage, None);
    (manager.agents)
        .seed_saved_record(manager, &workspace.id, &plan.id, record, None)
        .await
        .unwrap();
}

/// Restart the daemon once the stopped agent's wrapper reported its exit
/// and the end reached the completion steps `steps`, then let the
/// reattached wrapper report its exit again: the new daemon records the
/// agent's end for the stop `shoal stop` asked, as its record says.
async fn restart_in_completion(steps: &[ExecutionState]) {
    let (root, manager) = manager().await;
    let (workspace, plan, child) = stopping(&manager, root.path()).await;
    saved_for_stop(&manager, &workspace, &plan, &StopRequest::manual().cause).await;
    for step in steps {
        (manager.agents.record_completion_step(&plan.id, *step)).await;
    }
    assert_eq!(
        state(&manager, &workspace, &plan).await,
        *steps.last().unwrap()
    );

    let reopened = restart(&manager).await;
    let (mut wrapper_side, reattaching) =
        reattached(&reopened, &plan, &child, Some("claude")).await;
    assert_eq!(
        state(&reopened, &workspace, &plan).await,
        ExecutionState::Stopping
    );
    // Its wrapper paused for the stop and reported its exit before the
    // restart, and reports it again at once.
    report_exit(&mut wrapper_side).await;
    guard("the reattachment", reattaching)
        .await
        .unwrap()
        .unwrap();
    assert!(executions(&reopened, &workspace).await.is_empty());
    let cause = serde_json::to_value(StopRequest::manual().cause).unwrap();
    assert_eq!(
        agent_ends(&reopened, &workspace).await,
        [("agent_stopped".to_owned(), cause)]
    );
}

#[tokio::test]
async fn a_daemon_restart_once_the_exit_is_reported_ends_the_agent_for_the_recorded_stop() {
    restart_in_completion(&[ExecutionState::Finished]).await;
}

#[tokio::test]
async fn a_daemon_restart_while_stopping_survivors_ends_the_agent_for_the_recorded_stop() {
    use ExecutionState::{Finished, StoppingSurvivors};
    restart_in_completion(&[Finished, StoppingSurvivors]).await;
}

#[tokio::test]
async fn a_daemon_restart_while_verifying_ends_the_agent_for_the_recorded_stop() {
    use ExecutionState::{Finished, StoppingSurvivors, Verifying};
    restart_in_completion(&[Finished, StoppingSurvivors, Verifying]).await;
}

#[tokio::test]
async fn an_exit_the_recorded_stop_never_reached_stays_the_agents_own() {
    let (root, manager) = manager().await;
    let (workspace, plan, child) = stopping(&manager, root.path()).await;

    let reopened = restart(&manager).await;
    let (mut wrapper_side, reattaching) =
        reattached(&reopened, &plan, &child, Some("claude")).await;
    // Its agent exited on its own before the stop reached it, so it
    // ignores the stop sent again and saved nothing for it: its session
    // stays for `shoal resume`.
    assert!(matches!(
        read(&mut wrapper_side).await,
        Control::Pause { .. }
    ));
    report_exit(&mut wrapper_side).await;
    guard("the reattachment", reattaching)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        agent_ends(&reopened, &workspace).await,
        [("agent_exited".to_owned(), serde_json::Value::Null)]
    );
}

#[tokio::test]
async fn a_daemon_restart_after_a_restarts_pause_ends_the_agent_for_it() {
    let (root, manager) = manager().await;
    let (workspace, StartedExecution { plan, .. }, child) = running(&manager, root.path()).await;
    // A restart's stop records no request. The wrapper paused for it and
    // finished for a new wrapper before the restart.
    saved_for_stop(&manager, &workspace, &plan, &EndCause::Restart).await;

    let reopened = restart(&manager).await;
    let (mut wrapper_side, reattaching) =
        reattached(&reopened, &plan, &child, Some("claude")).await;
    report_exit(&mut wrapper_side).await;
    guard("the reattachment", reattaching)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        agent_ends(&reopened, &workspace).await,
        [("agent_stopped".to_owned(), serde_json::Value::Null)]
    );
    // What it saved stays a stopped agent, for the new wrapper to restore,
    // instead of a last session.
    let saved = reopened.agents.saved(&workspace.id).await.unwrap();
    assert_eq!(saved.agents.len(), 1);
    assert!(saved.sessions.is_empty());
}

#[tokio::test]
async fn an_exit_after_a_handoff_saved_since_the_reattach_stays_the_agents_own() {
    let (root, manager) = manager().await;
    let (workspace, StartedExecution { plan, .. }, child) = running(&manager, root.path()).await;

    let reopened = restart(&manager).await;
    let (mut wrapper_side, reattaching) =
        reattached(&reopened, &plan, &child, Some("claude")).await;
    // A restart begun after the reattach saved its handoff, and the agent
    // exited on its own before the restart's stop reached it.
    let agent = TrackedAgent::named("claude");
    (reopened.agents)
        .seed_stopping(&*reopened, &workspace.id, &plan.id, &agent)
        .await
        .unwrap();
    report_exit(&mut wrapper_side).await;
    guard("the reattachment", reattaching)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        agent_ends(&reopened, &workspace).await,
        [("agent_exited".to_owned(), serde_json::Value::Null)]
    );
    let saved = reopened.agents.saved(&workspace.id).await.unwrap();
    assert_eq!(saved.sessions.len(), 1);
}
