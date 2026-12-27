//! What a reattaching wrapper hears when the daemon refuses it or cannot
//! decide, and how an end the store refused reaches its record.
use super::read;
use crate::daemon::execution_connection::{ExecutionContext, execute, reattach};
use crate::daemon::test_support::{manager, repository};
use crate::daemon::{Manager, executions::ExecutionKind, scope::Caller};
use crate::process::identity::Identity;
use crate::protocol::{
    self, Body, Control, Envelope, ErrorCode, ExecutionEvent, Reattach, Response,
};
use crate::state::ExecutionState;
use anyhow::Result;
use shoal_core::test_support::stalls::guard;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::test_support::refusals::{self, Changes, Refusal};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, BufReader};
use tokio::net::UnixStream;
use tokio::task::JoinHandle;

const FULL: &str = "database or disk is full";

/// A command whose wrapper is this process and runs in a new workspace,
/// connected to the daemon once it acknowledged the start.
struct Command {
    workspace: crate::model::Workspace,
    wrapper_side: BufReader<UnixStream>,
    executing: JoinHandle<Result<()>>,
    /// What its wrapper reattaches with.
    reattach: Reattach,
}

async fn running_command(manager: &Arc<Manager>, root: &std::path::Path) -> Command {
    let path = repository(root, "repo");
    let repo = (manager.repositories)
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "command".into(), None, None, None)
        .await
        .unwrap();
    let wrapper = crate::process::identity::capture(std::process::id())
        .unwrap()
        .unwrap();
    let (client, server) = UnixStream::pair().unwrap();
    let executing = tokio::spawn(execute(
        server,
        1,
        manager.agents.clone(),
        manager.clone(),
        ExecutionContext {
            worktree: None,
            space: SpaceSelector::id(&workspace.id),
            wrapper: wrapper.clone(),
            kind: ExecutionKind::Command,
            agent: None,
            recover: false,
            reattach: true,
            job: false,
            jobserver: false,
            shoal_run: false,
            publish: false,
            caller: Caller::root().clone(),
            queue_entry: None,
            cache_claim: None,
            demo: None,
            origin: None,
            merge: None,
        },
        manager.gates.owned_operation().await,
    ));
    let mut wrapper_side = BufReader::new(client);
    let response: Response = read(&mut wrapper_side).await;
    let Body::Execution(plan) = response.body else {
        panic!("the command was not registered");
    };
    let started = ExecutionEvent::Started {
        account: None,
        child: None,
        group_id: wrapper.pid,
        restored: false,
        restored_from: Vec::new(),
        reports_status: false,
    };
    protocol::write(wrapper_side.get_mut(), &started)
        .await
        .unwrap();
    assert!(matches!(read(&mut wrapper_side).await, Control::Started));
    Command {
        workspace,
        wrapper_side,
        executing,
        reattach: reattachment(plan.id, plan.scope_token, wrapper),
    }
}

fn reattachment(execution: ExecutionId, scope_token: ScopeToken, wrapper: Identity) -> Reattach {
    Reattach {
        narrowing: Default::default(),
        mode: None,
        model: Default::default(),
        execution,
        group_id: wrapper.pid,
        wrapper,
        child: None,
        scope_token,
        agent: None,
        recover: false,
        running_ms: 0,
        awaiting_restore: None,
        between_runs: false,
        reports_status: false,
        space_number: None,
    }
}

/// A command in a new workspace whose wrapper, this process, runs it while
/// the daemon that started it is gone: the next daemon finds its execution
/// unknown. Returns what its wrapper reattaches with.
async fn interrupted_command(
    manager: &Arc<Manager>,
    root: &std::path::Path,
) -> (crate::model::Workspace, Reattach) {
    let path = repository(root, "repo");
    let repo = (manager.repositories)
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "interrupted".into(), None, None, None)
        .await
        .unwrap();
    let wrapper = crate::process::identity::capture(std::process::id())
        .unwrap()
        .unwrap();
    let started = (manager.agents)
        .begin_execution(
            &**manager,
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
    manager.agents.detach_execution(&**manager, &id).await;
    manager.spaces.interrupted_operations().await.unwrap();
    let request = Reattach {
        child: Some(wrapper.clone()),
        ..reattachment(id, started.plan.scope_token.clone(), wrapper)
    };
    (workspace, request)
}

/// The wrapper's side of a reattachment with `request`, and the daemon's
/// task serving it.
async fn reattach_with(
    manager: &Arc<Manager>,
    request: &Reattach,
) -> (BufReader<UnixStream>, JoinHandle<Result<()>>) {
    let (client, server) = UnixStream::pair().unwrap();
    let serving = tokio::spawn(reattach(
        server,
        Envelope {
            protocol: protocol::VERSION,
            id: 7,
        },
        manager.agents.clone(),
        manager.clone(),
        request.clone(),
        manager.gates.owned_operation().await,
    ));
    (BufReader::new(client), serving)
}

/// Everything the daemon sent the wrapper until it closed the connection.
async fn rest(wrapper_side: &mut BufReader<UnixStream>) -> Vec<u8> {
    let mut sent = Vec::new();
    guard(
        "the connection's close",
        wrapper_side.read_to_end(&mut sent),
    )
    .await
    .unwrap();
    sent
}

async fn state(manager: &Manager, workspace: &crate::model::Workspace) -> Vec<ExecutionState> {
    let executions = (manager.spaces.workspace_executions(&workspace.id))
        .await
        .unwrap();
    executions.iter().map(|execution| execution.state).collect()
}

/// A store that refuses the reattachment's write leaves the wrapper
/// unanswered, which keeps its command and tries again; once the store
/// writes again, the wrapper attaches.
#[tokio::test]
async fn a_reattachment_the_store_refuses_goes_unanswered_and_attaches_later() {
    let (root, manager) = manager().await;
    let (workspace, request) = interrupted_command(&manager, root.path()).await;
    Refusal::of(&["executions"], FULL)
        .impose_in(&manager.store)
        .await
        .unwrap();

    let (mut wrapper_side, serving) = reattach_with(&manager, &request).await;

    assert!(rest(&mut wrapper_side).await.is_empty());
    guard("the reattachment", serving).await.unwrap().unwrap();
    assert_eq!(state(&manager, &workspace).await, [ExecutionState::Unknown]);
    refusals::lift_in(&manager.store).await.unwrap();
    let (mut wrapper_side, _serving) = reattach_with(&manager, &request).await;
    let response: Response = read(&mut wrapper_side).await;
    assert!(matches!(response.body, Body::Ok), "{:?}", response.body);
    assert_eq!(state(&manager, &workspace).await, [ExecutionState::Running]);
}

/// A wrapper that presents another execution's token or identity is
/// refused, which stops its command.
#[tokio::test]
async fn a_reattachment_with_a_wrong_token_or_identity_is_refused() {
    let (root, manager) = manager().await;
    let (workspace, request) = interrupted_command(&manager, root.path()).await;
    let stranger = Identity {
        birth: "another process".into(),
        ..request.wrapper.clone()
    };
    let wrong = [
        Reattach {
            scope_token: ScopeToken::generate(),
            ..request.clone()
        },
        Reattach {
            wrapper: stranger,
            ..request.clone()
        },
        Reattach {
            execution: ExecutionId::generate(),
            ..request.clone()
        },
    ];

    for wrong in wrong {
        let (mut wrapper_side, serving) = reattach_with(&manager, &wrong).await;
        let response: Response = read(&mut wrapper_side).await;
        guard("the refusal", serving).await.unwrap().unwrap();
        assert!(
            matches!(
                &response.body,
                Body::Error {
                    code: ErrorCode::ExecutionFailed,
                    ..
                }
            ),
            "{:?}",
            response.body
        );
    }
    assert_eq!(state(&manager, &workspace).await, [ExecutionState::Unknown]);
}

/// A command whose reported exit the store refused to record, refusing the
/// `refused` changes of execution records: the daemon closed its connection
/// without acknowledging the exit. Returns its workspace and what its
/// wrapper reattaches with.
async fn unrecorded_end(
    manager: &Arc<Manager>,
    root: &std::path::Path,
    refused: Changes,
) -> (crate::model::Workspace, Reattach) {
    let Command {
        workspace,
        mut wrapper_side,
        executing,
        reattach,
    } = running_command(manager, root).await;
    Refusal::of(&["executions"], FULL)
        .only(refused)
        .impose_in(&manager.store)
        .await
        .unwrap();
    report_exit(&mut wrapper_side).await;
    assert!(rest(&mut wrapper_side).await.is_empty());
    guard("the unrecorded end", executing)
        .await
        .unwrap()
        .unwrap_err();
    refusals::lift_in(&manager.store).await.unwrap();
    (workspace, reattach)
}

async fn report_exit(wrapper_side: &mut BufReader<UnixStream>) {
    let finished = ExecutionEvent::Finished {
        exit_code: 0,
        error: None,
        memory: None,
    };
    protocol::write(wrapper_side.get_mut(), &finished)
        .await
        .unwrap();
}

/// Reattach the command's wrapper with `request`, then report its exit
/// again, and return how the daemon acknowledges it.
async fn report_exit_again(manager: &Arc<Manager>, request: &Reattach) -> Control {
    let (mut wrapper_side, serving) = reattach_with(manager, request).await;
    let response: Response = read(&mut wrapper_side).await;
    assert!(matches!(response.body, Body::Ok), "{:?}", response.body);
    report_exit(&mut wrapper_side).await;
    let acknowledged = read(&mut wrapper_side).await;
    guard("the reported end", serving).await.unwrap().unwrap();
    acknowledged
}

/// An end the store refused, as a full disk refuses each of its writes,
/// leaves the execution to reconciliation, which marks it unknown without a
/// restart. Its wrapper reattaches and reports the exit again, which ends
/// the execution.
#[tokio::test]
async fn an_end_the_store_refuses_goes_to_reconciliation() {
    let (root, manager) = manager().await;
    let (workspace, request) = unrecorded_end(&manager, root.path(), Changes::All).await;
    let id = &request.execution;
    assert!(!manager.agents.executions().is_connected(id).await);

    (manager.agents.reconcile_interrupted_agents(&*manager))
        .await
        .unwrap();

    assert_eq!(state(&manager, &workspace).await, [ExecutionState::Unknown]);
    let acknowledged = report_exit_again(&manager, &request).await;
    assert!(matches!(acknowledged, Control::Finished { complete: true }));
    assert!(state(&manager, &workspace).await.is_empty());
}

/// A wrapper that reattaches after an unrecorded end before reconciliation
/// marked it unknown hears no answer, and attaches once it is marked.
#[tokio::test]
async fn an_unrecorded_end_takes_no_reattachment_until_reconciliation_marks_it() {
    let (root, manager) = manager().await;
    // Only the verified end, which forgets the record, is refused.
    let (workspace, request) = unrecorded_end(&manager, root.path(), Changes::Removals).await;
    let (mut wrapper_side, serving) = reattach_with(&manager, &request).await;

    assert!(rest(&mut wrapper_side).await.is_empty());
    guard("the reattachment", serving).await.unwrap().unwrap();
    (manager.agents.reconcile_interrupted_agents(&*manager))
        .await
        .unwrap();

    let acknowledged = report_exit_again(&manager, &request).await;
    assert!(matches!(acknowledged, Control::Finished { complete: true }));
    assert!(state(&manager, &workspace).await.is_empty());
}
