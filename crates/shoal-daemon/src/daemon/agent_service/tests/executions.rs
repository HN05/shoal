use crate::daemon::agent_service::AgentRecords;
use crate::daemon::agents::ProtectionExt;
use crate::daemon::executions::stopping::StopPolicy;
use crate::daemon::executions::*;
use crate::daemon::scope::Caller;
use crate::daemon::test_support::{install_hook_script, manager, repository};
use crate::daemon::{Manager, claims::ClaimMode};
use crate::{
    daemon::store,
    model::Workspace,
    process::identity::{self as process, Identity},
    protocol::Reattach,
    state::{ExecutionState, WorkspaceState},
};
use anyhow::Result;
use shoal_core::test_support::stalls::guard;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::executions::ExecutionKind;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::test_support::refusals::Refusal;
use std::{fs, sync::Arc};
use std::{path::Path, time::Duration};
use tokio::time::sleep;

pub(super) async fn fixture(hook: &str) -> (tempfile::TempDir, Arc<Manager>, Workspace) {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "execution".into(), None, None, None)
        .await
        .unwrap();
    fs::write(
        workspace.path.join(".shoal.toml"),
        "hooks.pre_setup = 'before.sh'\n",
    )
    .unwrap();
    let script = workspace.path.join("before.sh");
    install_hook_script(&script, &format!("set -eu\n{hook}\n"));
    (root, manager, workspace)
}

async fn setup_finished(manager: &Manager, workspace: &Workspace) -> bool {
    let state = manager.store.state();
    crate::daemon::workspace::status::setup_finished(&state, &workspace.id).unwrap()
}

#[tokio::test]
async fn registration_rolls_back_setup_reservation_when_insertion_fails() {
    let (_root, manager, workspace) = fixture("exit 0").await;
    let was_finished = setup_finished(&manager, &workspace).await;
    Refusal::of(&["executions"], "injected registration failure")
        .impose_in(&manager.store)
        .await
        .unwrap();
    let error = manager
        .agents
        .begin_execution(
            &*manager,
            workspace.id.as_str(),
            None,
            ExecutionKind::Setup,
            Caller::root(),
        )
        .await
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("injected registration failure"),
        "{error:#}"
    );
    let after = manager.spaces.workspace_by_id(&workspace.id).await.unwrap();
    assert_eq!(after.state, workspace.state);
    assert_eq!(setup_finished(&manager, &workspace).await, was_finished);
    assert!(!manager.agents.executions().has_connections().await);
    assert!(manager.agents.executions().scopes().await.is_empty());
    ((manager.claims).space_resources([&workspace.id], ClaimMode::Exclusive))
        .await
        .unwrap()
        .release()
        .await
        .unwrap();
}

/// A second workspace of `workspace`'s repository, with `access` to
/// `workspace`'s worktree, and the execution of `kind` it registers there.
async fn registered_by_another_space(
    manager: &Arc<Manager>,
    workspace: &Workspace,
    access: crate::model::Access,
    kind: ExecutionKind,
) -> (Workspace, Result<StartedExecution>) {
    let other = manager
        .create_workspace(workspace.repository_id(), "other".into(), None, None, None)
        .await
        .unwrap();
    let started = registered_by(manager, &other.id, (workspace, access), kind).await;
    (other, started)
}

/// Give the space `space` `access` to `workspace`'s worktree, which a writer
/// holds.
async fn grant(
    manager: &Manager,
    space: &SpaceId,
    (workspace, access): (&Workspace, crate::model::Access),
) {
    let (space, worktree) = (space.clone(), workspace.repository.worktree.id.clone());
    (manager.store)
        .write(move |tx| {
            let hold = (access == crate::model::Access::Write)
                .then(shoal_protocol::model::WorktreeHold::default);
            shoal_spaces::accesses::records::grant(tx, &space, &worktree, access, hold);
            Ok(())
        })
        .await
        .unwrap();
}

/// The execution of `kind` the space `space` registers in `workspace`'s
/// worktree, which `access` gives it.
async fn registered_by(
    manager: &Arc<Manager>,
    space: &SpaceId,
    (workspace, access): (&Workspace, crate::model::Access),
    kind: ExecutionKind,
) -> Result<StartedExecution> {
    grant(manager, space, (workspace, access)).await;
    let selector = SpaceSelector::id(space);
    let request = ExecutionRequest {
        worktree: Some(workspace.repository.worktree.id.clone()),
        ..Default::default()
    };
    guard(
        "the placed execution's start",
        manager.agents.begin_execution_placed(
            &**manager,
            &selector,
            None,
            kind,
            Caller::root(),
            request,
        ),
    )
    .await
}

#[tokio::test]
async fn a_chat_s_setup_in_a_worktree_it_writes_prepares_that_worktree() {
    let (_root, manager, workspace) = fixture("exit 0").await;
    let chat = crate::daemon::test_support::chat(&manager, "reader", "chat", None, None).await;

    let write = (&workspace, crate::model::Access::Write);
    let started = registered_by(&manager, &chat.id, write, ExecutionKind::Setup).await;

    let started = started.unwrap();
    assert_eq!(started.plan.space.path, workspace.path);
    let state = manager.store.state();
    let row = shoal_store::spaces::worktree_row(&state, &workspace.repository.worktree.id);
    assert_eq!(row.unwrap().state, WorkspaceState::Preparing);
}

#[tokio::test]
async fn the_user_sets_up_and_inspects_a_worktree_they_hold() {
    let (_root, manager, workspace) = fixture("exit 0").await;
    let write = (&workspace, crate::model::Access::Write);
    let root = SpaceId::root();

    let started = registered_by(&manager, &root, write, ExecutionKind::Setup).await;

    let started = started.unwrap();
    assert_eq!(started.plan.space.path, workspace.path);
    let worktree = &workspace.repository.worktree.id;
    let inspected = (manager.spaces)
        .inspect_workspace_at(&*manager, &SpaceSelector::id(&root), Some(worktree))
        .await
        .unwrap();
    assert_eq!(inspected.workspace.state, WorkspaceState::Preparing);
}

#[tokio::test]
async fn a_failed_pre_setup_fails_the_worktree_it_ran_in_and_not_its_space_s_own() {
    let (_root, manager, workspace) = fixture("exit 3").await;

    let write = crate::model::Access::Write;
    let (other, started) =
        registered_by_another_space(&manager, &workspace, write, ExecutionKind::Setup).await;

    started.unwrap_err();
    let state = manager.store.state();
    let states = (
        (shoal_store::spaces::worktree_row(&state, &workspace.repository.worktree.id).unwrap())
            .state,
        (shoal_store::spaces::workspace_row(&state, &other.id).unwrap()).state,
    );
    assert_eq!(states, (WorkspaceState::Failed, WorkspaceState::Ready));
}

#[tokio::test]
async fn a_setup_in_a_worktree_its_space_writes_prepares_that_worktree() {
    let (_root, manager, workspace) = fixture("exit 0").await;

    let write = crate::model::Access::Write;
    let (other, started) =
        registered_by_another_space(&manager, &workspace, write, ExecutionKind::Setup).await;

    let started = started.unwrap();
    assert_eq!(started.plan.space.path, workspace.path);
    let worktree = &workspace.repository.worktree.id;
    let state = manager.store.state();
    let recorded = shoal_store::executions::get(&state, &started.plan.id).unwrap();
    assert_eq!(recorded.details.worktree_id.as_ref(), Some(worktree));
    let states = (
        (shoal_store::spaces::worktree_row(&state, worktree).unwrap()).state,
        (shoal_store::spaces::workspace_row(&state, &other.id).unwrap()).state,
    );
    assert_eq!(states, (WorkspaceState::Preparing, WorkspaceState::Ready));
}

#[tokio::test]
async fn a_chat_inspects_a_worktree_it_writes_without_leases_of_its_own() {
    let (_root, manager, workspace) = fixture("exit 0").await;
    let chat = crate::daemon::test_support::chat(&manager, "reader", "chat", None, None).await;
    let write = (&workspace, crate::model::Access::Write);
    grant(&manager, &chat.id, write).await;
    let worktree = &workspace.repository.worktree.id;

    let inspection = (manager.spaces)
        .inspect_workspace_at(&*manager, &SpaceSelector::id(&chat.id), Some(worktree))
        .await
        .unwrap();

    let inspected = &inspection.workspace;
    assert_eq!(
        (&inspected.id, &inspected.repository.worktree.id),
        (&chat.id, worktree)
    );
    assert!(inspection.resources.is_empty());
}

#[tokio::test]
async fn only_a_space_with_access_to_a_worktree_inspects_it() {
    let (_root, manager, workspace) = fixture("exit 0").await;
    let chat = crate::daemon::test_support::chat(&manager, "reader", "chat", None, None).await;
    let selector = SpaceSelector::id(&chat.id);
    let worktree = &workspace.repository.worktree.id;
    let inspect = || (manager.spaces).inspect_workspace_at(&*manager, &selector, Some(worktree));

    let refused = inspect().await.unwrap_err().to_string();
    grant(&manager, &chat.id, (&workspace, crate::model::Access::Read)).await;
    let inspection = inspect().await.unwrap();

    assert!(refused.contains("has no access to worktree"), "{refused}");
    assert_eq!(&inspection.workspace.repository.worktree.id, worktree);
}

#[tokio::test]
async fn a_setup_in_a_worktree_its_space_only_reads_is_refused() {
    let (_root, manager, workspace) = fixture("exit 0").await;

    let read = crate::model::Access::Read;
    let (_, started) =
        registered_by_another_space(&manager, &workspace, read, ExecutionKind::Setup).await;

    let Err(error) = started else {
        panic!("the setup is refused");
    };
    let error = format!("{error:#}");
    assert!(error.contains("does not write worktree"), "{error}");
    let state = manager.store.state();
    let worktree = &workspace.repository.worktree.id;
    let row = shoal_store::spaces::worktree_row(&state, worktree).unwrap();
    assert_eq!(row.state, WorkspaceState::Ready);
}

#[tokio::test]
async fn a_command_in_a_worktree_its_space_writes_is_refused() {
    let (_root, manager, workspace) = fixture("exit 0").await;

    let write = crate::model::Access::Write;
    let (_, started) =
        registered_by_another_space(&manager, &workspace, write, ExecutionKind::Command).await;

    let Err(error) = started else {
        panic!("the command is refused");
    };
    let error = format!("{error:#}");
    assert!(error.contains("only setup names another"), "{error}");
    let state = manager.store.state();
    let worktree = &workspace.repository.worktree.id;
    let row = shoal_store::spaces::worktree_row(&state, worktree).unwrap();
    assert_eq!(row.state, WorkspaceState::Ready);
    assert!(shoal_store::executions::all(&state).is_empty());
}

#[tokio::test]
async fn registration_publishes_atomically_and_preserves_stop_during_pre_setup() {
    let (_root, manager, workspace) =
        fixture(": > hook-started\nwhile [ ! -f hook-release ]; do sleep 0.01; done").await;
    let held = manager.gates.lock_git(workspace.repository_id()).await;
    let git_gate = manager.gates.git_gate(workspace.repository_id());
    drop(held);
    // Pause publication after persistence, with registration still in flight.
    let scopes = manager.agents.executions().scopes().await;
    let starting = {
        let manager = manager.clone();
        let id = workspace.id.clone();
        tokio::spawn(async move {
            manager
                .agents
                .begin_execution(
                    &*manager,
                    id.as_str(),
                    None,
                    ExecutionKind::Setup,
                    Caller::root(),
                )
                .await
        })
    };
    guard("the execution's record", async {
        loop {
            let id = workspace.id.clone();
            let executions = manager
                .store
                .write(move |db| store::executions(&db.state(), &id))
                .await
                .unwrap();
            if !executions.is_empty() {
                break;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(manager.agents.executions().connections_locked());
    assert!(git_gate.try_lock().is_err());
    assert!(
        ((manager.claims).space_resources([&workspace.id], ClaimMode::Shared))
            .await
            .is_err()
    );
    drop(scopes);
    guard("the start hook", async {
        while !workspace.path.join("hook-started").exists() {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(git_gate.try_lock().is_ok());
    assert!(
        ((manager.claims).space_resources([&workspace.id], ClaimMode::Shared))
            .await
            .is_err()
    );
    let (token, caller) = {
        let scopes = manager.agents.executions().scopes().await;
        let (token, caller) = scopes.iter().next().unwrap();
        (token.clone(), caller.clone())
    };
    assert_eq!(caller.space_id, workspace.id);
    assert_eq!(caller.kind(), Some(ExecutionKind::Setup));
    let mut stop = manager
        .agents
        .executions()
        .connections()
        .await
        .stop_channel(caller.execution_id().unwrap())
        .unwrap()
        .subscribe();
    let stopping = {
        let manager = manager.clone();
        let id = workspace.id.clone();
        // Setup's reservation already excludes new executions. Exercise the
        // notification path directly while the wrapper still awaits its plan.
        tokio::spawn(async move {
            manager
                .agents
                .stop_executions(
                    &*manager,
                    &id,
                    StopPolicy::RequireCompleteProof,
                    &crate::daemon::executions::StopRequest::removal(),
                )
                .await
        })
    };
    guard("the stop", stop.changed()).await.unwrap();
    fs::write(workspace.path.join("hook-release"), "").unwrap();
    let started = guard("the start", starting).await.unwrap().unwrap();
    assert!(*started.stop.borrow());
    assert_eq!(Some(&started.plan.id), caller.execution_id());
    assert_eq!(started.plan.scope_token, token);
    ((manager.claims).space_resources([&workspace.id], ClaimMode::Exclusive))
        .await
        .unwrap()
        .release()
        .await
        .unwrap();
    manager
        .agents
        .finish_execution_after_scan(
            &*manager,
            started.plan.id,
            ExecutionKind::Setup,
            Some(1),
            Some(Ok(process::Scan::default())),
        )
        .await
        .unwrap();
    guard("the stop", stopping).await.unwrap().unwrap();
    assert!(
        manager
            .coordination
            .caller(&*manager, &token)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn pre_setup_failure_and_identity_change_close_registration() {
    for hook in ["exit 7", "mv .git .git.saved"] {
        let (_root, manager, workspace) = fixture(hook).await;
        let error = manager
            .agents
            .begin_execution(
                &*manager,
                workspace.id.as_str(),
                None,
                ExecutionKind::Setup,
                Caller::root(),
            )
            .await
            .unwrap_err();
        let after = manager.spaces.workspace_by_id(&workspace.id).await.unwrap();
        assert_eq!(after.state, WorkspaceState::Failed);
        assert!(!setup_finished(&manager, &workspace).await);
        assert_eq!(after.error.as_deref(), Some(format!("{error:#}").as_str()));
        let id = workspace.id.clone();
        // Real process visibility may be incomplete on the host. Failure still
        // closes the connection/scope, retaining any uncertain record as unknown.
        let executions = manager
            .store
            .write(move |db| store::executions(&db.state(), &id))
            .await
            .unwrap();
        assert!(
            executions
                .iter()
                .all(|execution| execution.state == ExecutionState::Unknown)
        );
        assert!(!manager.agents.executions().has_connections().await);
        assert!(manager.agents.executions().scopes().await.is_empty());
        ((manager.claims).space_resources([&workspace.id], ClaimMode::Exclusive))
            .await
            .unwrap()
            .release()
            .await
            .unwrap();
    }
}

/// A process waiting in `directory`, carrying the marker of `execution` when
/// one is given.
fn waiting_process(directory: &Path, execution: Option<&str>) -> tokio::process::Child {
    let mut command = tokio::process::Command::new("sh");
    command
        .args(["-c", "echo running; read line"])
        .current_dir(directory)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("SHOAL_TEST_PROCESS", "1")
        .stdin(std::process::Stdio::piped())
        .process_group(0);
    if let Some(execution) = execution {
        command.env(crate::env::EXECUTION_ID, execution);
    }
    crate::daemon::test_support::spawn_marked_child(&mut command)
}

#[tokio::test]
async fn unreadable_process_keeps_finished_execution_unknown() {
    for kind in [ExecutionKind::Command, ExecutionKind::Setup] {
        let (_root, manager, workspace) = fixture("exit 0").await;
        let wrapper = crate::process::identity::capture(std::process::id())
            .unwrap()
            .unwrap();
        let started = manager
            .agents
            .begin_execution(
                &*manager,
                workspace.id.as_str(),
                Some(wrapper),
                kind,
                Caller::root(),
            )
            .await
            .unwrap();
        fs::remove_file(workspace.path.join(".shoal.toml")).unwrap();
        fs::remove_file(workspace.path.join("before.sh")).unwrap();
        // Reading it again shows the marker where macOS does not hide it.
        let mut child = waiting_process(&workspace.path, Some(started.plan.id.as_str()));
        let identity = crate::process::identity::capture(child.id().unwrap())
            .unwrap()
            .unwrap();
        let scan = || crate::process::identity::Scan {
            unreadable: vec![crate::process::identity::Unattributed::alone(
                identity.clone(),
            )],
            ..Default::default()
        };
        assert!(
            !manager
                .agents
                .finish_execution_after_scan(
                    &*manager,
                    started.plan.id.clone(),
                    kind,
                    Some(0),
                    Some(Ok(scan()))
                )
                .await
                .unwrap()
        );
        let query_id = started.plan.id.clone();
        let execution = store::find_execution(&manager.store.state(), &query_id)
            .unwrap()
            .unwrap();
        assert_eq!(execution.state, ExecutionState::Unknown);
        assert!(
            !manager
                .agents
                .executions()
                .is_connected(&execution.id)
                .await
        );
        assert!(
            manager
                .coordination
                .caller(&*manager, &started.plan.scope_token)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            manager
                .spaces
                .cleanup_snapshot(&*manager, &workspace.id)
                .await
                .unwrap()
                .is_none()
        );
        if kind == ExecutionKind::Setup {
            assert_eq!(
                manager
                    .spaces
                    .workspace_by_id(&workspace.id)
                    .await
                    .unwrap()
                    .state,
                WorkspaceState::Failed
            );
            assert!(!setup_finished(&manager, &workspace).await);
        }
        child.kill().await.unwrap();
        child.wait().await.unwrap();
        assert!(
            manager
                .agents
                .finish_execution_after_scan(
                    &*manager,
                    started.plan.id.clone(),
                    kind,
                    Some(0),
                    Some(Ok(scan()))
                )
                .await
                .unwrap()
        );
        let query_id = started.plan.id;
        assert!(
            store::find_execution(&manager.store.state(), &query_id)
                .unwrap()
                .is_none()
        );
        if kind == ExecutionKind::Command {
            assert!(
                manager
                    .spaces
                    .cleanup_snapshot(&*manager, &workspace.id)
                    .await
                    .unwrap()
                    .is_some()
            );
        }
    }
}

#[tokio::test]
async fn recorded_child_and_unverified_group_block_completion_without_markers() {
    for recorded_child in [true, false] {
        let (_root, manager, workspace) = fixture("exit 0").await;
        let started = manager
            .agents
            .begin_execution(
                &*manager,
                workspace.id.as_str(),
                process::capture(std::process::id()).unwrap(),
                ExecutionKind::Setup,
                Caller::root(),
            )
            .await
            .unwrap();
        let mut child = waiting_process(&workspace.path, None);
        let identity = process::capture(child.id().unwrap()).unwrap().unwrap();
        manager
            .agents
            .record_execution_child(
                started.plan.id.clone(),
                recorded_child.then_some(identity.clone()),
                identity.pid,
            )
            .await
            .unwrap();
        assert!(
            !manager
                .agents
                .finish_execution_after_scan(
                    &*manager,
                    started.plan.id.clone(),
                    ExecutionKind::Setup,
                    Some(0),
                    Some(Ok(process::Scan::default()))
                )
                .await
                .unwrap()
        );
        assert_eq!(
            manager
                .spaces
                .workspace_by_id(&workspace.id)
                .await
                .unwrap()
                .state,
            WorkspaceState::Failed
        );
        assert!(!setup_finished(&manager, &workspace).await);
        let error = manager
            .spaces
            .workspace_by_id(&workspace.id)
            .await
            .unwrap()
            .repository
            .worktree
            .error
            .unwrap();
        assert!(error.contains(&format!("PID {}", identity.pid)), "{error}");
        assert!(
            error.contains(if recorded_child {
                "owned processes still running"
            } else {
                "unverified process-group survivors"
            }),
            "{error}"
        );
        child.kill().await.unwrap();
        child.wait().await.unwrap();
        // The reporting wrapper is still alive but its command/group is gone.
        assert!(
            manager
                .agents
                .finish_execution_after_scan(
                    &*manager,
                    started.plan.id,
                    ExecutionKind::Setup,
                    Some(0),
                    Some(Ok(process::Scan::default()))
                )
                .await
                .unwrap()
        );
    }
}

#[tokio::test]
async fn setup_preserves_inventory_failure_in_its_retained_diagnostic() {
    let (_root, manager, workspace) = fixture("exit 0").await;
    let started = manager
        .agents
        .begin_execution(
            &*manager,
            workspace.id.as_str(),
            None,
            ExecutionKind::Setup,
            Caller::root(),
        )
        .await
        .unwrap();
    assert!(
        !manager
            .agents
            .finish_execution_after_scan(
                &*manager,
                started.plan.id,
                ExecutionKind::Setup,
                Some(0),
                Some(Err(anyhow::anyhow!("inventory fixture refused"))),
            )
            .await
            .unwrap()
    );
    let workspace = manager.spaces.workspace_by_id(&workspace.id).await.unwrap();
    assert_eq!(workspace.state, WorkspaceState::Failed);
    let error = workspace.repository.worktree.error.unwrap();
    assert!(error.contains("inventory fixture refused"), "{error}");
}

#[tokio::test]
async fn reattachment_requires_the_recorded_identities_and_scope_token() {
    let (_root, manager, workspace) = fixture("true").await;
    let wrapper = process::capture(std::process::id()).unwrap().unwrap();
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
    let id = started.plan.id.clone();
    let token = started.plan.scope_token.clone();
    manager
        .agents
        .record_execution_child(id.clone(), Some(wrapper.clone()), wrapper.pid)
        .await
        .unwrap();
    drop(started);
    // A restart forgets connections and scopes and marks the record unknown.
    manager.agents.detach_execution(&*manager, &id).await;
    manager.spaces.interrupted_operations().await.unwrap();
    assert!(
        manager
            .coordination
            .caller(&*manager, &token)
            .await
            .unwrap()
            .is_none()
    );
    let request = Reattach {
        narrowing: Default::default(),
        mode: None,
        model: Default::default(),
        execution: id.clone(),
        wrapper: wrapper.clone(),
        child: Some(wrapper.clone()),
        group_id: wrapper.pid,
        scope_token: token.clone(),
        agent: Some("codex".into()),
        recover: true,
        running_ms: 0,
        awaiting_restore: None,
        between_runs: false,
        reports_status: false,
        space_number: None,
    };
    let stranger = Identity {
        pid: wrapper.pid,
        birth: "another process".into(),
        unique: None,
    };
    for request in [
        Reattach {
            execution: ExecutionId::generate(),
            ..request.clone()
        },
        Reattach {
            scope_token: ScopeToken::generate(),
            ..request.clone()
        },
        Reattach {
            child: None,
            ..request.clone()
        },
        Reattach {
            group_id: wrapper.pid + 1,
            ..request.clone()
        },
        Reattach {
            wrapper: stranger,
            ..request.clone()
        },
    ] {
        let refused = manager.agents.reattach_execution(&*manager, &request).await;
        assert!(
            matches!(refused, Err(ReattachFailure::Refused(_))),
            "{refused:?}"
        );
    }
    assert!(!manager.agents.executions().is_connected(&id).await);
    let reattached = manager
        .agents
        .reattach_execution(&*manager, &request)
        .await
        .unwrap();
    assert_eq!(&reattached.space.id, &workspace.id);
    assert!(manager.agents.executions().is_connected(&id).await);
    let caller = manager
        .coordination
        .caller(&*manager, &token)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(caller.execution_id(), Some(&id));
    assert_eq!(caller.kind(), Some(ExecutionKind::Command));
    assert!(
        manager
            .agents
            .executions()
            .with_agent(&id, |_| ())
            .await
            .is_some()
    );
    let inspection = manager
        .spaces
        .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    assert_eq!(inspection.executions[0].state, ExecutionState::Running);
    // Its connection holds it, so the wrapper tries again later.
    let undecided = manager.agents.reattach_execution(&*manager, &request).await;
    assert!(
        matches!(undecided, Err(ReattachFailure::Undecided(_))),
        "{undecided:?}"
    );
}

/// A wrapper waiting to restore its stopped agent reattaches after the daemon
/// forgot the stopped child, and the agent stays stopped for the restore.
#[tokio::test]
async fn a_wrapper_awaiting_a_restore_reattaches_after_its_child_was_forgotten() {
    let (_root, manager, workspace) = fixture("true").await;
    let wrapper = process::capture(std::process::id()).unwrap().unwrap();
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
    let id = started.plan.id.clone();
    let request = Reattach {
        narrowing: Default::default(),
        mode: None,
        model: Default::default(),
        execution: id.clone(),
        wrapper: wrapper.clone(),
        child: Some(wrapper.clone()),
        group_id: wrapper.pid,
        scope_token: started.plan.scope_token.clone(),
        agent: Some("codex".into()),
        recover: true,
        running_ms: 0,
        awaiting_restore: None,
        between_runs: false,
        reports_status: false,
        space_number: None,
    };
    drop(started);
    // The record names no child, as after a proven pause, and a restart
    // marks it unknown.
    manager.agents.detach_execution(&*manager, &id).await;
    manager.spaces.interrupted_operations().await.unwrap();
    let refused = manager.agents.reattach_execution(&*manager, &request).await;
    assert!(
        matches!(refused, Err(ReattachFailure::Refused(_))),
        "{refused:?}"
    );
    let protection = crate::model::Protection::load(crate::daemon::overload::Pressure::Memory(
        shoal_protocol::test_support::pressure::IN_USE,
    ));
    let reattached = manager
        .agents
        .reattach_execution(
            &*manager,
            &Reattach {
                awaiting_restore: Some(protection.clone()),
                ..request
            },
        )
        .await
        .unwrap();
    assert!(*reattached.stop.borrow());
    assert_eq!(manager.agents.agent_overload(&id).await, Some(protection));
}

/// What a command's registration decides for its workspace in `state`.
async fn command_reservation(
    manager: &Manager,
    workspace: &Workspace,
    state: WorkspaceState,
) -> Result<()> {
    manager.spaces.set_state(&workspace.id, state, None).await?;
    let (space, worktree) = (
        workspace.id.clone(),
        workspace.repository.worktree.id.clone(),
    );
    manager
        .store
        .write(move |tx| {
            ExecutionKind::Command.reserve(tx, &AgentRecords, (&space, &worktree), None)
        })
        .await
}

#[tokio::test]
async fn a_command_waits_only_for_a_state_that_passes() {
    let (_root, manager, workspace) = fixture("exit 0").await;
    let updating = command_reservation(&manager, &workspace, WorkspaceState::Updating).await;
    assert!(updating.unwrap_err().is::<Reserved>());
    for lasting in [WorkspaceState::Failed, WorkspaceState::Removing] {
        let refused = command_reservation(&manager, &workspace, lasting)
            .await
            .unwrap_err();
        assert!(!refused.is::<Reserved>(), "{lasting}: {refused:#}");
        let reason = crate::refusal::Reason::of(&refused);
        assert_eq!(reason, Some(crate::refusal::Reason::NotReady), "{lasting}");
    }
}

/// A command's start in `workspace`, begun while `held` holds it, once the
/// start waits for that to end or has given up.
async fn command_started_during(
    manager: &Arc<Manager>,
    workspace: &Workspace,
    held: WorkspaceState,
) -> tokio::task::JoinHandle<Result<StartedExecution>> {
    let _held = manager
        .spaces
        .reserve_lifecycle(&workspace.id, held)
        .await
        .unwrap();
    let watchers = manager.store.record_watchers();
    let start = {
        let manager = manager.clone();
        let id = workspace.id.clone();
        tokio::spawn(async move {
            manager
                .agents
                .begin_execution_placed(
                    &*manager,
                    &SpaceSelector::id(&id),
                    None,
                    ExecutionKind::Command,
                    Caller::root(),
                    ExecutionRequest {
                        shoal_run: true,
                        ..Default::default()
                    },
                )
                .await
        })
    };
    guard("the start's record watch", async {
        while manager.store.record_watchers() == watchers && !start.is_finished() {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(shoal_store::executions::of_space(&manager.store.state(), &workspace.id).is_empty());
    start
}

/// Start a command in `workspace` while an update holds it, then end the
/// update in `after`, returning the command's start.
async fn command_started_during_update(
    manager: &Arc<Manager>,
    workspace: &Workspace,
    after: WorkspaceState,
) -> Result<StartedExecution> {
    let start = command_started_during(manager, workspace, WorkspaceState::Updating).await;
    manager
        .spaces
        .set_state(&workspace.id, after, None)
        .await
        .unwrap();
    guard("the start", start).await.unwrap()
}

#[tokio::test]
async fn shoal_run_waits_for_the_output_update_before_registering() {
    let (_root, manager, workspace) = fixture("exit 0").await;
    let started = command_started_during_update(&manager, &workspace, WorkspaceState::Ready)
        .await
        .unwrap();
    assert_eq!(started.space.id, workspace.id);
}

#[tokio::test]
async fn a_command_started_during_an_update_that_fails_is_refused() {
    let (_root, manager, workspace) = fixture("exit 0").await;
    let refused = command_started_during_update(&manager, &workspace, WorkspaceState::Failed)
        .await
        .unwrap_err();
    let reason = crate::refusal::Reason::of(&refused);
    assert_eq!(
        reason,
        Some(crate::refusal::Reason::NotReady),
        "{refused:#}"
    );
}

#[tokio::test]
async fn a_command_started_while_a_repair_has_its_worktree_away_runs_once_it_ends() {
    let (root, manager, workspace) = fixture("exit 0").await;
    // A reclamation holds the workspace while its worktree does not verify.
    let away = root.path().join("away");
    fs::rename(&workspace.path, &away).unwrap();
    let start = command_started_during(&manager, &workspace, WorkspaceState::Reconciling).await;
    fs::rename(&away, &workspace.path).unwrap();
    manager
        .spaces
        .set_state(&workspace.id, WorkspaceState::Ready, None)
        .await
        .unwrap();
    let started = guard("the start", start).await.unwrap().unwrap();
    assert_eq!(started.space.id, workspace.id);
}

#[tokio::test]
async fn an_agent_registering_during_an_update_is_refused_instead_of_waiting() {
    let (_root, manager, workspace) = fixture("exit 0").await;
    let _held = manager
        .spaces
        .reserve_lifecycle(&workspace.id, WorkspaceState::Updating)
        .await
        .unwrap();
    // Its registration holds the queue's admission, which a stop needs.
    let refused = guard(
        "the refusal",
        manager
            .agents
            .begin_agent_execution(&*manager, workspace.id.as_str()),
    )
    .await
    .unwrap_err();
    let reason = crate::refusal::Reason::of(&refused);
    assert_eq!(
        reason,
        Some(crate::refusal::Reason::NotReady),
        "{refused:#}"
    );
}

/// The error of a registration whose worktree did not verify.
fn unverified() -> anyhow::Error {
    anyhow::anyhow!("workspace directory is missing")
}

async fn first_look(
    manager: &Manager,
    workspace: &Workspace,
) -> shoal_agents::executions::FirstLook {
    let worktree = workspace.repository.worktree.id.clone();
    let generation = manager.spaces.lifecycle_generation(&worktree).await;
    shoal_agents::executions::FirstLook {
        worktree,
        generation: generation.unwrap(),
    }
}

#[tokio::test]
async fn a_registration_failing_while_an_operation_that_passes_holds_it_waits() {
    let (_root, manager, workspace) = fixture("exit 0").await;
    let looked = first_look(&manager, &workspace).await;
    let error = unverified();
    let refused = || {
        manager
            .agents
            .reservation_refused(&*manager, &error, Some(&looked))
    };
    assert!(!refused().await.unwrap());
    // As when a move reserves the workspace after the start's first look.
    let _held = manager
        .spaces
        .reserve_lifecycle(&workspace.id, WorkspaceState::Reconciling)
        .await
        .unwrap();
    assert!(refused().await.unwrap());
}

#[tokio::test]
async fn a_registration_failing_after_an_operation_came_and_went_retries() {
    let (_root, manager, workspace) = fixture("exit 0").await;
    let looked = first_look(&manager, &workspace).await;
    // As when a checkpoint restore begins after the start's first look and
    // returns the workspace to the same state before its registration fails.
    let _held = manager
        .spaces
        .reserve_lifecycle(&workspace.id, WorkspaceState::Restoring)
        .await
        .unwrap();
    manager
        .spaces
        .set_state(&workspace.id, WorkspaceState::Ready, None)
        .await
        .unwrap();
    assert!(
        (manager
            .agents
            .reservation_refused(&*manager, &unverified(), Some(&looked)))
        .await
        .unwrap()
    );
}

mod stopping;

#[tokio::test]
async fn setup_rechecks_creation_after_taking_the_git_gate() -> Result<()> {
    use shoal_daemon_base::claims::{ClaimKind, Wanted};
    let (_root, manager, workspace) = fixture("exit 0").await;
    let git = manager.gates.lock_git(workspace.repository_id()).await;
    let starting = manager.agents.begin_execution(
        &*manager,
        workspace.id.as_str(),
        None,
        ExecutionKind::Setup,
        Caller::root(),
    );
    tokio::pin!(starting);
    tokio::select! {
        result = &mut starting => anyhow::bail!("setup passed the held Git gate: {result:?}"),
        _ = guard("the creation claim's release", manager.claims.creation_unclaimed.notified()) => {}
    }
    let creation = manager
        .claims
        .try_take(Wanted::exclusive(
            ClaimKind::Creation,
            [&workspace.repository.worktree.id],
        ))
        .await?
        .ok_or_else(|| anyhow::anyhow!("the deferred attempt could not claim creation"))?;
    drop(git);
    tokio::select! {
        result = &mut starting => anyhow::bail!("setup passed active seeding: {result:?}"),
        _ = guard("a refused claim", manager.claims.refused.notified()) => {}
    }
    let seed = manager
        .gates
        .try_lock_git(workspace.repository_id())
        .expect("the seed build must be able to check out while creation is active");
    drop(seed);
    creation.release().await?;
    let execution = guard("the start", starting).await?;
    manager
        .agents
        .finish_execution(&*manager, execution.plan.id, ExecutionKind::Setup, Some(0))
        .await?;
    Ok(())
}
