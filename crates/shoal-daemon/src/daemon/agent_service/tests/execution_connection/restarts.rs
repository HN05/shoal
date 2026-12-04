//! A daemon restart in the middle of an execution's stop or completion,
//! which the next daemon resumes from the execution's record.
use super::*;
use crate::daemon::executions::StopRequest;
use crate::daemon::test_support::overload::{executions, restart};
use crate::model::ExecutionPlan;
use crate::model::Workspace;
use crate::process::identity::Identity;
use crate::state::ExecutionState;

/// A command that runs in a new workspace, with this test's process as its
/// wrapper and child, which the daemon asked to stop for `shoal stop`.
async fn stopping(manager: &Manager, root: &std::path::Path) -> (Workspace, ExecutionPlan) {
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
    let id = started.plan.id.clone();
    (manager.agents)
        .record_execution_child(id.clone(), Some(wrapper.clone()), wrapper.pid)
        .await
        .unwrap();
    let connections = manager.agents.executions().connections().await;
    let request = StopRequest::manual();
    let asked = (manager.agents).request_stop(&connections, &id, &request);
    assert!(asked.await.unwrap());
    drop(connections);
    (workspace, started.plan)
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

/// Reattach this test's process as the wrapper of `plan` to `manager`,
/// returning the wrapper's side of the connection and its task.
async fn reattached(
    manager: &Arc<Manager>,
    plan: &ExecutionPlan,
) -> (BufReader<UnixStream>, tokio::task::JoinHandle<Result<()>>) {
    let wrapper = own_process();
    let (client, server) = UnixStream::pair().unwrap();
    let reattaching = tokio::spawn(reattach(
        server,
        crate::protocol::Encoding::MessagePack,
        crate::protocol::Envelope {
            protocol: crate::protocol::VERSION,
            id: 7,
        },
        manager.agents.clone(),
        manager.clone(),
        Reattach {
            narrowing: Default::default(),
            mode: None,
            model: Default::default(),
            execution: plan.id.clone(),
            wrapper: wrapper.clone(),
            child: Some(wrapper.clone()),
            group_id: wrapper.pid,
            scope_token: plan.scope_token.clone(),
            agent: None,
            recover: false,
            running_ms: 0,
            awaiting_restore: None,
            between_runs: false,
            reports_status: false,
        },
        manager.gates.owned_operation().await,
    ));
    let mut wrapper_side = BufReader::new(client);
    let response: Response = read(&mut wrapper_side).await;
    assert!(matches!(response.body, Body::Ok), "{:?}", response.body);
    (wrapper_side, reattaching)
}

/// Report the command's exit, as a wrapper does again to a new daemon,
/// and read the daemon's acknowledgement.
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
            Control::ProgramStatus { .. } => {}
            control => panic!("expected the execution to finish, got {control:?}"),
        }
    }
}

#[tokio::test]
async fn a_daemon_restart_while_stopping_resumes_the_recorded_stop() {
    let (root, manager) = manager().await;
    let (workspace, plan) = stopping(&manager, root.path()).await;
    assert_eq!(
        state(&manager, &workspace, &plan).await,
        ExecutionState::Stopping
    );

    let reopened = restart(&manager).await;
    assert_eq!(
        state(&reopened, &workspace, &plan).await,
        ExecutionState::Unknown
    );
    let (mut wrapper_side, reattaching) = reattached(&reopened, &plan).await;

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
    bounded(reattaching).await.unwrap().unwrap();
    assert!(executions(&reopened, &workspace).await.is_empty());
}

#[tokio::test]
async fn a_daemon_restart_while_verifying_resumes_the_completion_of_the_stop() {
    let (root, manager) = manager().await;
    let (workspace, plan) = stopping(&manager, root.path()).await;
    for step in [ExecutionState::Finished, ExecutionState::Verifying] {
        (manager.agents.record_completion_step(&plan.id, step)).await;
    }
    assert_eq!(
        state(&manager, &workspace, &plan).await,
        ExecutionState::Verifying
    );

    let reopened = restart(&manager).await;
    let (mut wrapper_side, reattaching) = reattached(&reopened, &plan).await;
    // Its wrapper, which reported its exit, ignores the stop and sends that
    // report again; the new daemon completes the stop from its record.
    assert_eq!(
        state(&reopened, &workspace, &plan).await,
        ExecutionState::Stopping
    );
    assert!(matches!(
        read(&mut wrapper_side).await,
        Control::Pause { .. }
    ));
    report_exit(&mut wrapper_side).await;
    bounded(reattaching).await.unwrap().unwrap();
    assert!(executions(&reopened, &workspace).await.is_empty());
}
