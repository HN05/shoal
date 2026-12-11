use crate::daemon::scope::Access;
use crate::{
    daemon::{
        scope::{Caller, ScopedExecution},
        test_support::{manager, repository},
    },
    protocol::{CommitStart, WorkspaceMethod},
};
use shoal_protocol::space_names::SpaceSelector;

#[tokio::test]
async fn workspace_processes_create_workspaces_at_a_commit_only_below_their_own() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let create_branch =
        |name: &str| manager.create_workspace(&repo.id, name.into(), None, None, None);
    let own = create_branch("own").await.unwrap();
    let other = create_branch("other").await.unwrap();
    manager
        .agents
        .executions()
        .issue_scope(
            "scope".into(),
            Caller {
                space_id: own.id.clone(),
                execution: Some(ScopedExecution {
                    id: "execution".into(),
                    kind: crate::daemon::executions::ExecutionKind::Command,
                    agent_execution: None,
                }),
                granted: None,
                access: Access::Full,
                vouched: None,
                device: None,
            },
        )
        .await;
    for (parent, allowed) in [
        (Some(own.id.clone()), true),
        (Some(other.id.clone()), false),
        // Without one it goes below the caller's own workspace.
        (None, true),
    ] {
        let mut request = WorkspaceMethod::CreateCommitWorkspace {
            repository: (&repo.id).into(),
            parent: parent.clone().map(SpaceSelector::from),
            start: CommitStart::Revision(None),
            options: Default::default(),
        };
        let authorized =
            crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut request).await;
        assert_eq!(authorized.is_ok(), allowed, "{parent:?}");
        if parent.is_none() {
            let WorkspaceMethod::CreateCommitWorkspace { parent, .. } = request else {
                unreachable!()
            };
            assert_eq!(parent, Some(SpaceSelector::id(&own.id)));
        }
    }
}
