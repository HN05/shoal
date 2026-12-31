use crate::daemon::execution_connection::*;
use crate::daemon::scope::Access;
use crate::daemon::test_support::{manager, repository};
use crate::daemon::{Manager, executions::ExecutionKind, scope::Caller};
use crate::protocol::{
    self, Body, Control, ErrorCode, ExecutionEvent, Reattach, Response, ScopeMemory,
};
use anyhow::Result;
use shoal_core::test_support::stalls::guard;
use shoal_protocol::agent_ends::{EndingSignal, SessionEnd, SignalTarget};
use shoal_protocol::executions::TrackedAgent;
use shoal_protocol::references::WrittenIn;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::ThreadOpening;
use shoal_store::test_support::refusals::Refusal;
use std::sync::Arc;
use tokio::io::BufReader;
use tokio::net::UnixStream;

async fn read<T: serde::de::DeserializeOwned>(stream: &mut BufReader<UnixStream>) -> T {
    guard("the daemon's message", protocol::read(stream))
        .await
        .unwrap()
}

#[tokio::test]
async fn scoped_merge_answers_with_its_approval_request() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "merger".into(), None, None, None)
        .await
        .unwrap();
    let (client, server) = UnixStream::pair().unwrap();
    let executing = tokio::spawn(execute(
        server,
        3,
        manager.agents.clone(),
        manager.clone(),
        ExecutionContext {
            worktree: None,
            space: SpaceSelector::id(&workspace.id),
            wrapper: crate::process::identity::capture(std::process::id())
                .unwrap()
                .unwrap(),
            kind: ExecutionKind::Merge,
            agent: None,
            recover: false,
            reattach: false,
            job: false,
            jobserver: false,
            shoal_run: false,
            cache_claim: None,
            publish: false,
            queue_entry: None,
            demo: None,
            origin: None,
            merge: None,
            caller: Caller {
                space_id: workspace.id.clone(),
                execution: None,
                granted: None,
                access: Access::Full,
                vouched: None,
                device: None,
            },
        },
        manager.gates.owned_operation().await,
    ));
    let response: Response = read(&mut BufReader::new(client)).await;
    guard("the execution's end", executing)
        .await
        .unwrap()
        .unwrap();
    let Body::ApprovalRequest(request) = response.body else {
        panic!("merge was not held for approval: {:?}", response.body);
    };
    assert_eq!(request.target, crate::daemon::approvals::Target::Merge);
    let notifications = manager.notifications.list(true, 10).await.unwrap();
    assert!(
        notifications
            .iter()
            .any(|n| n.kind == crate::daemon::notifications::AlertKind::ApprovalRequested),
        "{notifications:?}"
    );
}

#[tokio::test]
async fn shutdown_detaches_reattached_wrappers_and_stops_older_ones() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "detach".into(), None, None, None)
        .await
        .unwrap();
    let wrapper = crate::process::identity::capture(std::process::id())
        .unwrap()
        .unwrap();
    // A capable wrapper from before the restart.
    let started = manager
        .agents
        .begin_execution(
            &*manager,
            workspace.id.as_str(),
            Some(wrapper.clone()),
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let detaching = started.plan.id.clone();
    manager
        .agents
        .record_execution_child(detaching.clone(), Some(wrapper.clone()), wrapper.pid)
        .await
        .unwrap();
    manager.agents.detach_execution(&*manager, &detaching).await;
    let (client, server) = UnixStream::pair().unwrap();
    let reattached = tokio::spawn(reattach(
        server,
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
            execution: detaching.clone(),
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
        },
        manager.gates.owned_operation().await,
    ));
    let mut capable = BufReader::new(client);
    let response: Response = read(&mut capable).await;
    assert!(matches!(response.body, Body::Ok) && response.id == 7);
    // A wrapper that cannot reattach, registered over the same protocol.
    let (client, server) = UnixStream::pair().unwrap();
    let executing = tokio::spawn(execute(
        server,
        8,
        manager.agents.clone(),
        manager.clone(),
        ExecutionContext {
            worktree: None,
            space: SpaceSelector::id(&workspace.id),
            wrapper: wrapper.clone(),
            kind: ExecutionKind::Command,
            agent: None,
            recover: false,
            reattach: false,
            job: false,
            jobserver: false,
            shoal_run: false,
            cache_claim: None,
            publish: false,
            queue_entry: None,
            demo: None,
            origin: None,
            merge: None,
            caller: Caller::root().clone(),
        },
        manager.gates.owned_operation().await,
    ));
    let mut legacy = BufReader::new(client);
    let response: Response = read(&mut legacy).await;
    assert!(!(manager.agents.spaces_an_exit_cuts_off().await.unwrap()).is_empty());
    let Body::Execution(plan) = response.body else {
        panic!("execution was not registered");
    };
    protocol::write(
        legacy.get_mut(),
        &ExecutionEvent::Started {
            account: None,
            child: None,
            group_id: wrapper.pid,
            restored: false,
            restored_from: Vec::new(),
            reports_status: false,
        },
    )
    .await
    .unwrap();
    assert!(matches!(read(&mut legacy).await, Control::Started));
    let shutdown = tokio::spawn({
        let manager = manager.clone();
        async move { manager.agents.stop_for_shutdown(&*manager).await }
    });
    assert!(matches!(read(&mut capable).await, Control::Detach));
    guard("the reattached execution's end", reattached)
        .await
        .unwrap()
        .unwrap();
    assert!(!manager.agents.executions().is_connected(&detaching).await);
    assert!(matches!(
        read(&mut legacy).await,
        Control::Pause {
            removed: false,
            shutdown: false,
            ..
        }
    ));
    protocol::write(
        legacy.get_mut(),
        &ExecutionEvent::Finished {
            exit_code: 0,
            error: None,
            memory: None,
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        read(&mut legacy).await,
        Control::Finished { complete: true }
    ));
    guard("the execution's end", executing)
        .await
        .unwrap()
        .unwrap();
    guard("the shutdown", shutdown).await.unwrap();
    assert!((manager.agents.spaces_an_exit_cuts_off().await.unwrap()).is_empty());
    // The detached execution awaits reattachment; the stopped one is gone.
    let executions = manager
        .spaces
        .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap()
        .executions;
    assert_eq!(executions.len(), 1);
    assert_eq!(executions[0].id, detaching);
    assert_ne!(executions[0].id, plan.id);
}

/// A command's execution in a new workspace, with the wrapper's side of
/// its connection, once the daemon registered it.
struct RegisteredCommand {
    workspace: crate::model::Workspace,
    wrapper_side: BufReader<UnixStream>,
    executing: tokio::task::JoinHandle<Result<()>>,
    /// What the wrapper reports starting.
    started: ExecutionEvent,
}

async fn registered_command(manager: &Arc<Manager>, root: &std::path::Path) -> RegisteredCommand {
    let path = repository(root, "repo");
    let repo = manager
        .repositories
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
            cache_claim: None,
            publish: false,
            caller: Caller::root().clone(),
            queue_entry: None,
            demo: None,
            origin: None,
            merge: None,
        },
        manager.gates.owned_operation().await,
    ));
    let mut wrapper_side = BufReader::new(client);
    let response: Response = read(&mut wrapper_side).await;
    assert!(matches!(response.body, Body::Execution(_)));
    let started = ExecutionEvent::Started {
        account: None,
        child: None,
        group_id: wrapper.pid,
        restored: false,
        restored_from: Vec::new(),
        reports_status: false,
    };
    RegisteredCommand {
        workspace,
        wrapper_side,
        executing,
        started,
    }
}

/// Finish the command with exit code 0.
async fn finish(wrapper_side: &mut BufReader<UnixStream>) {
    let finished = ExecutionEvent::Finished {
        exit_code: 0,
        error: None,
        memory: None,
    };
    protocol::write(wrapper_side.get_mut(), &finished)
        .await
        .unwrap();
}

#[tokio::test]
async fn running_executions_leave_daemon_operations_idle() {
    let (root, manager) = manager().await;
    let RegisteredCommand {
        workspace,
        mut wrapper_side,
        executing,
        started,
    } = registered_command(&manager, root.path()).await;
    // Until its child is recorded, the wrapper cannot reattach.
    assert!(manager.gates.try_quiesce().is_none());
    protocol::write(wrapper_side.get_mut(), &started)
        .await
        .unwrap();
    assert!(matches!(read(&mut wrapper_side).await, Control::Started));
    // An update can take every operation while the command still runs.
    let update = guard("the gates' quiescence", manager.gates.quiesce()).await;
    // A command exiting meanwhile reports to the replacement daemon.
    finish(&mut wrapper_side).await;
    guard("the execution's end", executing)
        .await
        .unwrap()
        .unwrap();
    drop(update);
    let executions = manager
        .spaces
        .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap()
        .executions;
    assert_eq!(executions.len(), 1);
    assert!(
        !manager
            .agents
            .executions()
            .is_connected(&executions[0].id)
            .await
    );
}

#[tokio::test]
async fn a_wrapper_registers_again_from_where_it_runs() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "upgraded".into(), None, None, None)
        .await
        .unwrap();
    let wrapper = crate::process::identity::capture(std::process::id())
        .unwrap()
        .unwrap();
    // A wrapper of an earlier release reported no place.
    let (client, server) = UnixStream::pair().unwrap();
    let executing = tokio::spawn(execute(
        server,
        1,
        manager.agents.clone(),
        manager.clone(),
        ExecutionContext {
            worktree: None,
            space: SpaceSelector::id(&workspace.id),
            wrapper,
            kind: ExecutionKind::Command,
            agent: None,
            recover: false,
            reattach: true,
            job: false,
            jobserver: false,
            shoal_run: false,
            cache_claim: None,
            publish: false,
            caller: Caller::root().clone(),
            queue_entry: None,
            demo: None,
            origin: None,
            merge: None,
        },
        manager.gates.owned_operation().await,
    ));
    let mut wrapper_side = BufReader::new(client);
    let response: Response = read(&mut wrapper_side).await;
    let Body::Execution(registered) = response.body else {
        panic!("execution was not registered: {:?}", response.body);
    };
    let origin = crate::sessions::Origin::created(crate::sessions::HostName::Zmx, "agent".into());
    protocol::write(
        wrapper_side.get_mut(),
        &ExecutionEvent::Register {
            origin: Some(Box::new(origin.clone())),
        },
    )
    .await
    .unwrap();
    let Control::Registered { plan } = read(&mut wrapper_side).await else {
        panic!("the wrapper did not register again");
    };
    assert_eq!(plan.id, registered.id);
    assert_eq!(plan.scope_token, registered.scope_token);
    assert_eq!(plan.environment, registered.environment);
    let executions = manager
        .spaces
        .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap()
        .executions;
    assert_eq!(executions[0].origin, Some(origin));
    protocol::write(
        wrapper_side.get_mut(),
        &ExecutionEvent::Finished {
            exit_code: 0,
            error: None,
            memory: None,
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        read(&mut wrapper_side).await,
        Control::Finished { .. }
    ));
    guard("the execution's end", executing)
        .await
        .unwrap()
        .unwrap();
}

/// The refusal of an agent's start in `workspace`, which leaves it no new
/// execution.
async fn refused_agent(manager: &Arc<Manager>, workspace: &crate::model::Workspace) -> String {
    let selector = SpaceSelector::id(&workspace.id);
    let ids = |executions: Vec<crate::model::Execution>| -> Vec<_> {
        executions
            .into_iter()
            .map(|execution| execution.id)
            .collect()
    };
    let recorded = ids(manager
        .spaces
        .inspect_workspace(&**manager, &selector)
        .await
        .unwrap()
        .executions);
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
            wrapper,
            kind: ExecutionKind::Command,
            agent: Some(shoal_protocol::executions::TrackedAgent::named("claude")),
            recover: true,
            reattach: false,
            job: false,
            jobserver: false,
            shoal_run: false,
            cache_claim: None,
            publish: false,
            caller: Caller::root().clone(),
            queue_entry: None,
            demo: None,
            origin: None,
            merge: None,
        },
        manager.gates.owned_operation().await,
    ));
    let response: Response = read(&mut BufReader::new(client)).await;
    guard("the execution's end", executing)
        .await
        .unwrap()
        .unwrap();
    let Body::Error { message, .. } = response.body else {
        panic!("the agent was admitted: {:?}", response.body);
    };
    let executions = ids(manager
        .spaces
        .inspect_workspace(&**manager, &selector)
        .await
        .unwrap()
        .executions);
    assert_eq!(executions, recorded);
    message
}

#[tokio::test]
async fn no_agent_starts_in_a_workspace_that_becomes_a_chat() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "fix-login".into(), None, None, None)
        .await
        .unwrap();
    // Its agent stopped, and the relocation has yet to make it the chat.
    let chat = crate::daemon::conversions::pending::ConvertedChat {
        agent: "claude".into(),
        execution: shoal_ids::execution_ids::ExecutionId::generate(),
        origin: None,
        mode: crate::model::chat_mode(),
        narrowing: Default::default(),
    };
    let pending =
        crate::daemon::conversions::Pending::Chat(crate::daemon::conversions::pending::ToChat {
            chat: Box::new(chat),
            held: true,
            leaving: None,
        });
    let id = workspace.id.clone();
    (manager.store)
        .write(move |tx| crate::daemon::conversions::pending::record(tx, &id, &pending))
        .await
        .unwrap();

    let refused = refused_agent(&manager, &workspace).await;

    assert!(refused.contains("leaves its worktree"), "{refused}");
}

#[tokio::test]
async fn no_agent_starts_in_a_workspace_a_chats_agent_moves_to() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let talk =
        crate::daemon::test_support::chat(&manager, "talk", "worker", Some(&repo), None).await;
    let converting = crate::daemon::conversions::Converting {
        chat: talk,
        mode: crate::config::modes::ModeName::DEFAULT,
    };
    // The chat's agent works on where it ran, its turn not yet ended.
    let workspace = manager
        .spaces
        .create_converted_workspace(
            &*manager,
            converting,
            "fix-login".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();

    let refused = refused_agent(&manager, &workspace).await;

    assert!(refused.contains("moves to its worktree"), "{refused}");
}

/// The daemon's first answer to a command in `workspace` whose wrapper
/// cannot reattach, as `shoal setup` and merges register, and the task
/// serving it.
async fn register_unattachable(
    manager: &Arc<Manager>,
    workspace: &crate::model::Workspace,
) -> (
    Body,
    BufReader<UnixStream>,
    tokio::task::JoinHandle<Result<()>>,
) {
    let wrapper = crate::process::identity::capture(std::process::id())
        .unwrap()
        .unwrap();
    let (client, server) = UnixStream::pair().unwrap();
    let executing = tokio::spawn(execute(
        server,
        9,
        manager.agents.clone(),
        manager.clone(),
        ExecutionContext {
            worktree: None,
            space: SpaceSelector::id(&workspace.id),
            wrapper,
            kind: ExecutionKind::Command,
            agent: None,
            recover: false,
            reattach: false,
            job: false,
            jobserver: false,
            shoal_run: false,
            cache_claim: None,
            publish: false,
            queue_entry: None,
            demo: None,
            origin: None,
            merge: None,
            caller: Caller::root().clone(),
        },
        manager.gates.owned_operation().await,
    ));
    let mut client = BufReader::new(client);
    let response: Response = read(&mut client).await;
    (response.body, client, executing)
}

#[tokio::test]
async fn an_exit_that_waits_refuses_commands_that_would_stop_with_it() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "held".into(), None, None, None)
        .await
        .unwrap();
    let _held = manager.gates.hold_back(crate::protocol::Exit::Restart);
    let (body, _client, executing) = register_unattachable(&manager, &workspace).await;
    let Body::Error { code, .. } = body else {
        panic!("the command was registered");
    };
    assert_eq!(code, ErrorCode::Exiting);
    assert!((manager.agents.spaces_an_exit_cuts_off().await.unwrap()).is_empty());
    let _ = guard("the execution's end", executing).await;

    // The setup of an operation the exit waits for still registers.
    let spec = crate::protocol::operations::OperationSpec::Prepare {
        worktree: None,
        workspace: SpaceSelector::id(&workspace.id),
        steps: Default::default(),
    };
    let operation = manager
        .spaces
        .start_operation(&manager.daemon(), spec, None, Caller::root())
        .await
        .unwrap();
    let (body, _client, executing) = register_unattachable(&manager, &workspace).await;
    assert!(matches!(body, Body::Execution(_)), "{body:?}");
    assert!(!(manager.agents.spaces_an_exit_cuts_off().await.unwrap()).is_empty());
    executing.abort();
    crate::daemon::operations::fake::take(&operation).exit(0);
}

/// The next status report `wrapper` receives, past its start's
/// acknowledgement.
async fn next_status(
    wrapper: &mut BufReader<UnixStream>,
) -> shoal_protocol::program_status::ProgramStatus {
    loop {
        match read(wrapper).await {
            Control::ProgramStatus { status } => return status,
            Control::Started => {}
            control => panic!("expected a status report, got {control:?}"),
        }
    }
}

#[tokio::test]
async fn a_wrapper_whose_terminal_reads_status_reports_hears_the_spaces_status() {
    use shoal_protocol::program_status::{ProgramState, Waits};
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "status".into(), None, None, None)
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
            agent: Some(TrackedAgent::named("codex")),
            recover: false,
            reattach: false,
            job: false,
            jobserver: false,
            shoal_run: false,
            cache_claim: None,
            publish: false,
            queue_entry: None,
            demo: None,
            origin: None,
            merge: None,
            caller: Caller::root().clone(),
        },
        manager.gates.owned_operation().await,
    ));
    let mut wrapper_side = BufReader::new(client);
    let response: Response = read(&mut wrapper_side).await;
    assert!(matches!(response.body, Body::Execution(_)));
    protocol::write(
        wrapper_side.get_mut(),
        &ExecutionEvent::Started {
            account: None,
            child: None,
            group_id: wrapper.pid,
            restored: false,
            restored_from: Vec::new(),
            reports_status: true,
        },
    )
    .await
    .unwrap();
    let status = next_status(&mut wrapper_side).await;
    assert_eq!(
        (status.state, status.title.as_str()),
        (ProgramState::Clear, "status")
    );
    let id = workspace.id.clone();
    manager
        .store
        .write(move |tx| {
            shoal_spaces::ready_marks::mark_space(tx, &id);
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(
        next_status(&mut wrapper_side).await.state,
        ProgramState::Done
    );

    // The space asks the user, which blocks it on them.
    let asking = crate::daemon::test_support::caller_in(&SpaceSelector::id(&workspace.id));
    let thread = manager
        .coordination
        .open_thread(
            &*manager,
            &asking,
            ThreadOpening::named("Database"),
            Some(shoal_protocol::threads::ThreadKind::Question),
            None,
            &WrittenIn::HERE,
        )
        .await
        .unwrap();
    let question = shoal_protocol::threads::NewPost {
        text: "Which database for [[s.]]?\nSQLite needs no server.".into(),
        ..Default::default()
    };
    manager
        .coordination
        .post_to_thread(
            &*manager,
            &asking,
            shoal_protocol::threads::ThreadNumber::Full(thread.number),
            question,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &WrittenIn::HERE,
        )
        .await
        .unwrap();
    let status = next_status(&mut wrapper_side).await;
    assert_eq!(
        status.state,
        ProgramState::Blocked {
            kind: Waits::Question
        }
    );
    let message = status.message.unwrap_or_default();
    let asked = format!("{}: Which database for s", thread.number.thread());
    assert!(
        message.starts_with(&asked) && message.contains("(status") && !message.contains("[["),
        "{message}"
    );
    manager
        .store
        .write(move |tx| shoal_coordination::test_support::delete_thread(tx, thread.id))
        .await
        .unwrap();
    assert_eq!(
        next_status(&mut wrapper_side).await.state,
        ProgramState::Done
    );
    manager
        .store
        .write(move |tx| shoal_spaces::ready_marks::forget(tx, &workspace.id, &[String::new()]))
        .await
        .unwrap();
    assert_eq!(
        next_status(&mut wrapper_side).await.state,
        ProgramState::Clear
    );
    protocol::write(
        wrapper_side.get_mut(),
        &ExecutionEvent::Finished {
            exit_code: 0,
            error: None,
            memory: None,
        },
    )
    .await
    .unwrap();
    loop {
        match read(&mut wrapper_side).await {
            Control::Finished { .. } => break,
            Control::ProgramStatus { .. } => {}
            control => panic!("expected the execution to finish, got {control:?}"),
        }
    }
    guard("the execution's end", executing)
        .await
        .unwrap()
        .unwrap();
}

mod checkpoints;
mod outdated_wrapper;
mod reattachment;
mod registration;
mod removals;
mod restart_steps;
mod restarts;

/// A wrapper waits for its start's acknowledgement under a time limit, so
/// a store too busy to read the execution's records keeps it waiting with
/// keepalives rather than leaving it silent.
#[tokio::test]
async fn a_busy_store_sends_a_starting_wrapper_keepalives() {
    let (root, manager) = manager().await;
    let RegisteredCommand {
        mut wrapper_side,
        executing,
        started,
        ..
    } = registered_command(&manager, root.path()).await;
    let (entered, stalled) = tokio::sync::oneshot::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let store = manager.store.clone();
    let busy = tokio::spawn(async move {
        store
            .write(move |_| {
                let _ = entered.send(());
                let _ = released.recv();
                Ok(())
            })
            .await
    });
    guard("the stalled request", stalled).await.unwrap();
    // The paused clock reaches the keepalive while the store stays busy.
    tokio::time::pause();
    protocol::write(wrapper_side.get_mut(), &started)
        .await
        .unwrap();
    assert!(matches!(read(&mut wrapper_side).await, Control::Keepalive));
    tokio::time::resume();
    release.send(()).unwrap();
    guard("the busy execution's end", busy)
        .await
        .unwrap()
        .unwrap();
    let acknowledged = loop {
        match read(&mut wrapper_side).await {
            Control::Keepalive => {}
            control => break control,
        }
    };
    assert!(matches!(acknowledged, Control::Started), "{acknowledged:?}");
    finish(&mut wrapper_side).await;
    guard("the execution's end", executing)
        .await
        .unwrap()
        .unwrap();
}

/// An agent's execution in a new workspace, with the wrapper's side of its
/// connection, once the daemon acknowledged its start.
struct RunningAgent {
    execution: shoal_ids::execution_ids::ExecutionId,
    workspace: crate::model::Workspace,
    wrapper_side: BufReader<UnixStream>,
    executing: tokio::task::JoinHandle<Result<()>>,
}

async fn running_agent(manager: &Arc<Manager>, root: &std::path::Path) -> RunningAgent {
    running_agent_from(manager, root, None, true).await
}

/// A running agent that restored from the stop `record` of the execution
/// `stopped`, when given, which its resume's claim holds while `claimed`.
async fn running_agent_from(
    manager: &Arc<Manager>,
    root: &std::path::Path,
    record: Option<&str>,
    claimed: bool,
) -> RunningAgent {
    let path = repository(root, "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "agent".into(), None, None, None)
        .await
        .unwrap();
    running_agent_in(manager, workspace, record, claimed).await
}

/// A running agent in `workspace`, restored as [`running_agent_from`] says.
async fn running_agent_in(
    manager: &Arc<Manager>,
    workspace: crate::model::Workspace,
    record: Option<&str>,
    claimed: bool,
) -> RunningAgent {
    let mut run = register_agent_in(manager, workspace, false).await;
    let mut restored_from = Vec::new();
    if let Some(record) = record {
        let stopped = shoal_ids::execution_ids::ExecutionId::from("stopped");
        (manager
            .agents
            .seed_saved_json(&**manager, &run.workspace.id, &stopped, record))
        .await
        .unwrap();
        // The restore that starts it claimed it first.
        if claimed {
            manager.agents.claim_saved_for_test(&stopped).await.unwrap();
        }
        restored_from.push(stopped);
    }
    run.started(None, restored_from).await;
    run
}

async fn register_agent_in(
    manager: &Arc<Manager>,
    workspace: crate::model::Workspace,
    recover: bool,
) -> RunningAgent {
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
            wrapper,
            kind: ExecutionKind::Command,
            agent: Some(TrackedAgent::named("claude")),
            recover,
            reattach: true,
            job: false,
            jobserver: false,
            shoal_run: false,
            cache_claim: None,
            publish: false,
            caller: Caller::root().clone(),
            queue_entry: None,
            demo: None,
            origin: None,
            merge: None,
        },
        manager.gates.owned_operation().await,
    ));
    let mut wrapper_side = BufReader::new(client);
    let response: Response = read(&mut wrapper_side).await;
    let Body::Execution(plan) = response.body else {
        panic!("agent execution was not registered");
    };
    RunningAgent {
        execution: plan.id,
        workspace,
        wrapper_side,
        executing,
    }
}

impl RunningAgent {
    async fn started(
        &mut self,
        child: Option<crate::process::identity::Identity>,
        restored_from: Vec<shoal_ids::execution_ids::ExecutionId>,
    ) {
        self.send(&ExecutionEvent::Started {
            account: shoal_protocol::usage::Account::new(
                shoal_protocol::usage::Login::ApiKey,
                "work",
            ),
            group_id: child
                .as_ref()
                .map_or_else(std::process::id, |child| child.pid),
            child,
            restored: !restored_from.is_empty(),
            restored_from,
            reports_status: false,
        })
        .await;
        assert!(matches!(
            read(&mut self.wrapper_side).await,
            Control::Started
        ));
    }

    async fn send(&mut self, event: &ExecutionEvent) {
        protocol::write(self.wrapper_side.get_mut(), event)
            .await
            .unwrap();
    }

    /// Report the pause `paused`, and return what the daemon answers
    /// restores the agent.
    async fn pause(&mut self, paused: &ExecutionEvent) -> shoal_protocol::executions::Restorer {
        self.send(paused).await;
        match read(&mut self.wrapper_side).await {
            Control::Saved { restorer } => restorer,
            control => panic!("the pause was answered with {control:?}"),
        }
    }

    /// Finish the run, its pause already reported, and return what the
    /// space's log records of each stop or exit of its agent: the event's
    /// kind, its kills and its cause.
    async fn finish(
        mut self,
        manager: &Manager,
    ) -> Vec<(String, Option<i64>, Option<serde_json::Value>)> {
        let finished = ExecutionEvent::Finished {
            exit_code: 143,
            error: None,
            memory: None,
        };
        self.send(&finished).await;
        assert!(matches!(
            read(&mut self.wrapper_side).await,
            Control::Finished { .. }
        ));
        guard("the execution's end", self.executing)
            .await
            .unwrap()
            .unwrap();
        let id = self.workspace.id.clone();
        (manager.store)
            .read(move |db| {
                let rows = shoal_store::test_support::journal::records(db, &id)?.into_iter();
                Ok(rows
                    .filter(|(kind, _)| matches!(kind.as_str(), "agent_stopped" | "agent_exited"))
                    .map(|(kind, record)| {
                        let agent = &record["agent"];
                        let cause = Some(agent["cause"].clone()).filter(|cause| !cause.is_null());
                        (kind, agent["oom_kills"].as_i64(), cause)
                    })
                    .collect())
            })
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn an_agents_pause_records_the_kills_of_the_run_it_stopped() {
    let (root, manager) = manager().await;
    let mut run = running_agent(&manager, root.path()).await;
    let paused = ExecutionEvent::Paused {
        memory: Some(ScopeMemory {
            oom_kills: 2,
            peak: 1 << 30,
        }),
        ended: None,
        closed: false,
        environment: Default::default(),
    };
    run.pause(&paused).await;
    let ends = run.finish(&manager).await;
    assert_eq!(ends, [("agent_stopped".to_owned(), Some(2), None)]);
    let alerts = manager.notifications.list(false, 1).await.unwrap();
    assert!(
        alerts[0].message.contains("killed 2"),
        "{}",
        alerts[0].message
    );
    // The stop's event records no exit code, but its alert reads the
    // wrapper's.
    assert!(
        alerts[0].message.contains("exited with code 143"),
        "{}",
        alerts[0].message
    );
}

/// A stop the daemon sends names its cause on the agent's stop.
#[tokio::test]
async fn an_agents_stop_records_the_cause_the_daemon_stopped_it_for() {
    let (root, manager) = manager().await;
    let mut run = running_agent(&manager, root.path()).await;
    let stopping = tokio::spawn({
        let (manager, id) = (manager.clone(), run.workspace.id.clone());
        async move {
            let request = crate::daemon::executions::StopRequest::manual();
            (manager.agents)
                .stop_space(&*manager, &SpaceSelector::id(&id), request)
                .await
        }
    });
    assert!(matches!(
        read(&mut run.wrapper_side).await,
        Control::Pause { .. }
    ));
    let paused = ExecutionEvent::Paused {
        memory: None,
        ended: None,
        closed: false,
        environment: Default::default(),
    };
    run.pause(&paused).await;
    let ends = run.finish(&manager).await;
    guard("the stop", stopping).await.unwrap().unwrap();
    let cause = serde_json::json!({"kind":"user_stop"});
    assert_eq!(ends, [("agent_stopped".to_owned(), None, Some(cause))]);
}

/// A stop that reaches a wrapper whose command already exited on its own
/// saves nothing, so the exit stays the agent's and keeps its session.
#[tokio::test]
async fn a_stop_that_crosses_the_agents_exit_keeps_its_session() {
    let (root, manager) = manager().await;
    let mut run = running_agent(&manager, root.path()).await;
    let stopping = tokio::spawn({
        let (manager, id) = (manager.clone(), run.workspace.id.clone());
        async move {
            let request = crate::daemon::executions::StopRequest::manual();
            (manager.agents)
                .stop_space(&*manager, &SpaceSelector::id(&id), request)
                .await
        }
    });
    assert!(matches!(
        read(&mut run.wrapper_side).await,
        Control::Pause { .. }
    ));
    finish_keeping_the_session(run, &manager).await;
    guard("the stop", stopping).await.unwrap().unwrap();
}

/// A protection stop that crosses the agent's exit leaves the handoff it
/// saved unused, whose discard keeps the session the exit leaves.
#[tokio::test]
async fn a_protection_stop_that_crosses_the_agents_exit_keeps_its_session() {
    let (root, manager) = manager().await;
    let mut run = running_agent(&manager, root.path()).await;
    let pressure =
        crate::daemon::overload::Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE);
    assert!(manager.agents.stop_for_overload(&*manager, pressure).await);
    assert!(matches!(
        read(&mut run.wrapper_side).await,
        Control::OverloadStop { .. }
    ));
    finish_keeping_the_session(run, &manager).await;
}

/// Finish `run`, whose wrapper ignored the stop it was sent since its
/// command had exited, and check that the exit is the agent's own and
/// leaves its last session.
async fn finish_keeping_the_session(run: RunningAgent, manager: &Manager) {
    let workspace = run.workspace.id.clone();
    let ends = run.finish(manager).await;
    assert_eq!(ends, [("agent_exited".to_owned(), None, None)]);
    let sessions = crate::daemon::test_support::last_sessions(manager, &workspace).await;
    assert_eq!(sessions.len(), 1, "{sessions:?}");
}

/// A wrapper that paused for the signal that ended its session, which the
/// daemon did not send, has its agent's stop name that signal.
#[tokio::test]
async fn an_agents_pause_records_the_signal_that_ended_its_session() {
    let (root, manager) = manager().await;
    let mut run = running_agent(&manager, root.path()).await;
    let ended = SessionEnd {
        signal: EndingSignal::Terminate,
        reached: SignalTarget::Agent,
    };
    let paused = ExecutionEvent::Paused {
        memory: None,
        ended: Some(ended),
        closed: false,
        environment: Default::default(),
    };
    run.pause(&paused).await;
    let ends = run.finish(&manager).await;
    let cause = serde_json::json!({"kind":"signal","signal":"SIGTERM","reached":"agent"});
    assert_eq!(ends, [("agent_stopped".to_owned(), None, Some(cause))]);
}

/// A hangup of a place the user closed, which its host confirmed, names
/// the close rather than the signal.
#[tokio::test]
async fn an_agents_pause_records_a_place_the_user_closed() {
    let (root, manager) = manager().await;
    let mut run = running_agent(&manager, root.path()).await;
    let paused = ExecutionEvent::Paused {
        memory: None,
        ended: Some(SessionEnd {
            signal: EndingSignal::Hangup,
            reached: SignalTarget::Wrapper,
        }),
        closed: true,
        environment: Default::default(),
    };
    run.pause(&paused).await;
    let ends = run.finish(&manager).await;
    let cause = serde_json::json!({"kind":"place_closed"});
    assert_eq!(ends, [("agent_stopped".to_owned(), None, Some(cause))]);
}

/// A SIGKILL while the agent's scope counted an OOM kill is the OOM
/// killer's: its stop names it, the kill counts toward its backoff, and
/// healthy readings taken before it no longer admit a restore.
#[tokio::test]
async fn an_agents_pause_after_an_oom_kill_counts_the_kill() {
    let (root, manager) = manager().await;
    let mut run = running_agent(&manager, root.path()).await;
    let recovery = manager.agents.overload_recovery();
    recovery.publish(Some(recovery.epoch()));
    let paused = ExecutionEvent::Paused {
        memory: Some(ScopeMemory {
            oom_kills: 1,
            peak: 1 << 30,
        }),
        ended: Some(SessionEnd {
            signal: EndingSignal::Kill,
            reached: SignalTarget::Agent,
        }),
        closed: false,
        environment: Default::default(),
    };
    run.pause(&paused).await;
    let id = run.workspace.id.clone();
    let ends = run.finish(&manager).await;
    let cause = serde_json::json!({"kind":"oom_kill"});
    assert_eq!(ends, [("agent_stopped".to_owned(), Some(1), Some(cause))]);
    let kills = manager.agents.counted_oom_kills(&id);
    assert_eq!(kills.map(|kills| kills.kills), Some(1));
    assert_eq!(recovery.published(), None);
}

/// An agent that restores from the record of a stop the OOM killer ended
/// unheard, as with `shoal resume --focus`, counts that kill as it starts,
/// before its wrapper consumes the record.
#[tokio::test]
async fn a_restore_from_an_uncounted_oom_kill_counts_it_as_it_starts() {
    let (root, manager) = manager().await;
    let record = r#"{"agent":"claude","mode":"worker","stage":"stopped",
        "cause":{"kind":"oom_kill"}}"#;
    let run = running_agent_from(&manager, root.path(), Some(record), true).await;

    let kills = manager.agents.counted_oom_kills(&run.workspace.id);
    assert_eq!(kills.map(|kills| kills.kills), Some(1));
}

/// A daemon restart between a resume's claim and its restore's start
/// releases the claim. The start, by a caller that may restore the space,
/// still takes what it restores, so the saved agent does not stay
/// resumable beside the running one.
#[tokio::test]
async fn a_restore_whose_claim_a_restart_released_takes_its_saved_agent() {
    let (root, manager) = manager().await;
    let record = r#"{"agent":"claude","mode":"worker","stage":"stopped"}"#;
    let run = running_agent_from(&manager, root.path(), Some(record), false).await;

    let saved = manager
        .agents
        .saved_entries(&run.workspace.id)
        .await
        .unwrap();
    assert!(saved.is_empty(), "{saved:?}");
}

/// A paused agent the store refuses to save, as once the disk is full,
/// fails its execution's connection rather than answering that it was
/// saved, so the execution stays recorded for reconciliation to save once
/// its processes are proven stopped.
#[tokio::test]
async fn a_paused_agent_the_store_refuses_keeps_its_execution() {
    let (root, manager) = manager().await;
    let mut run = running_agent(&manager, root.path()).await;
    Refusal::of(&["saved_work"], "database or disk is full")
        .impose_in(&manager.store)
        .await
        .unwrap();
    let ended = SessionEnd {
        signal: EndingSignal::Terminate,
        reached: SignalTarget::Agent,
    };
    let paused = ExecutionEvent::Paused {
        memory: None,
        ended: Some(ended),
        closed: false,
        environment: Default::default(),
    };

    run.send(&paused).await;

    let served = guard("the run's end", run.executing).await.unwrap();
    assert!(served.is_err(), "{served:?}");
    let left = (manager.spaces.workspace_executions(&run.workspace.id))
        .await
        .unwrap();
    assert_eq!(left.len(), 1, "{left:?}");
}

#[tokio::test]
async fn the_session_records_the_account_the_wrapper_reported_at_start() {
    use shoal_protocol::usage::{Account, Login};
    use shoal_store::log::{self, EntryClass, Query, Sequence};

    let (root, manager) = manager().await;
    let run = running_agent(&manager, root.path()).await;
    let space = run.workspace.id.clone();
    let project = manager.paths.home.join(".claude/projects/app");
    std::fs::create_dir_all(&project).unwrap();
    let reply = serde_json::json!({
        "type": "assistant", "version": "2.3.1",
        "message": {"id": "msg_1", "usage": {"output_tokens": 10}}
    });
    std::fs::write(project.join("session.jsonl"), format!("{reply}\n")).unwrap();
    manager
        .agents
        .report_agent_state(
            &*manager,
            &SpaceSelector::id(&space),
            shoal_protocol::state::AgentState::Working,
            Some(run.execution.clone()),
            Some("session".into()),
            None,
            None,
        )
        .await
        .unwrap();
    run.finish(&manager).await;
    manager.usage.serve();
    tokio::select! {
        () = manager.usage.run(&*manager) => panic!("usage loop stopped"),
        () = guard("the usage reading", manager.usage.read_now(space)) => {}
    }
    let entries = manager
        .store
        .read_log(|db| {
            log::entries(
                db,
                &Query {
                    class: Some(EntryClass::Usage),
                    ..Query::after(Sequence::START, 10)
                },
            )
        })
        .await
        .unwrap();
    assert_eq!(entries.len(), 1);
    let usage: shoal_usage::Usage = entries
        .into_iter()
        .next()
        .unwrap()
        .body
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(usage.account, Account::new(Login::ApiKey, "work"));
    assert_eq!(usage.tool.version.as_deref(), Some("2.3.1"));
}
