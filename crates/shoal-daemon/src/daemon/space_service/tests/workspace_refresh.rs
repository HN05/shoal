use crate::daemon::scope::{Access, Caller, ScopedExecution};
use crate::{
    daemon::test_support::{manager, repository},
    protocol::WorkspaceMethod,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

#[tokio::test]
async fn workspace_processes_refresh_only_their_own_tree() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = (manager.repositories)
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let create = |name: &str| manager.create_workspace(&repo.id, name.into(), None, None, None);
    let own = create("own").await.unwrap();
    let other = create("other").await.unwrap();
    (manager.agents.executions())
        .issue_scope("scope".into(), caller(&own.id, "execution"))
        .await;
    for (workspace, allowed) in [(&own, true), (&other, false)] {
        let mut request = WorkspaceMethod::RefreshWorkspace {
            workspace: SpaceSelector::id(&workspace.id),
        };
        let authorized =
            crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut request).await;
        assert_eq!(authorized.is_ok(), allowed, "{}", workspace.name);
    }
}

/// The scoped execution `execution` of the space `space`.
fn caller(space: &SpaceId, execution: &str) -> Caller {
    Caller {
        space_id: space.clone(),
        execution: Some(ScopedExecution {
            id: execution.into(),
            kind: crate::daemon::executions::ExecutionKind::Command,
            agent_execution: None,
        }),
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    }
}
