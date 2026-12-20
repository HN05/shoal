use crate::daemon::agent_service::tests::queue::{create, limit_globally, queued_in, register};
use crate::daemon::scope::Caller;
use crate::{
    daemon::{Manager, test_support::manager},
    model::{QueueEntry, QueueRequest, Repository, Workspace},
    protocol::operations::{OperationSpec, Preparation, QueuedLaunch},
    state::{QueueState, WorkspaceState},
};
use shoal_protocol::space_names::SpaceSelector;

/// The request of a start of an agent told to fix the login in `workspace`.
fn opening(workspace: &Workspace) -> QueueRequest {
    let launch = QueuedLaunch {
        prompt: Some("Fix the login".into()),
        ..QueuedLaunch::new("claude".parse().unwrap())
    };
    queued_in(workspace, launch)
}

/// A start of the `plan` of a new `child` workspace of `repository`,
/// admitted to the only slot, which took its entry and then failed its
/// setup.
async fn failed_start(
    manager: &Manager,
    repository: &Repository,
    plan: fn(&Workspace) -> QueueRequest,
) -> (Workspace, QueueEntry) {
    limit_globally(manager, 1);
    let child = create(manager, repository, "child").await;
    let starting = (manager.agents.queue_add(manager, plan(&child)))
        .await
        .unwrap()
        .entry
        .unwrap();
    assert_eq!(starting.state, QueueState::Starting);
    manager
        .agents
        .queue_attach(manager, &starting.id, &SpaceSelector::id(&child.id))
        .await
        .unwrap();
    let id = child.id.clone();
    manager
        .store
        .write(move |db| {
            shoal_store::test_support::lifecycles::put_workspace(db, &id, WorkspaceState::Failed)?;
            shoal_store::test_support::seeds::set_workspace_error(db, &id, Some("setup failed"))?;
            shoal_store::test_support::seeds::setup_finished(db, &id, false)
        })
        .await
        .unwrap();
    (child, starting)
}

#[tokio::test]
async fn a_start_whose_setup_failed_keeps_its_entry_while_its_preparation_runs() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let (child, starting) = failed_start(&manager, &repo, opening).await;
    let spec = OperationSpec::Prepare {
        worktree: None,
        workspace: SpaceSelector::id(&child.id),
        steps: Preparation::default(),
    };
    let operation = manager
        .spaces
        .start_operation(&manager.daemon(), spec, None, Caller::root())
        .await
        .unwrap();
    let _worker = crate::daemon::operations::fake::take(&operation);
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    let ids: Vec<_> = (manager
        .agents
        .queue_entries(&*manager)
        .await
        .unwrap()
        .into_iter())
    .map(|entry| (entry.id, entry.state))
    .collect();
    assert_eq!(ids, [(starting.id, QueueState::Starting)]);
}
