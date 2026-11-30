use crate::stand_in::Fixture;
use crate::state::ExecutionState;
use shoal_store::test_support::seeds;

#[tokio::test]
async fn records_report_only_running_executions() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let path = crate::stand_in::repository(root.path(), "repo");
    let repo = manager
        .register_repository(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "busy".into(), None, None, None)
        .await
        .unwrap();
    assert!(
        !manager
            .spaces
            .workspace_by_id(&workspace.id)
            .await
            .unwrap()
            .running
    );
    for (execution, state, running) in [
        ("lost", ExecutionState::Unknown, false),
        ("run", ExecutionState::Running, true),
    ] {
        let id = workspace.id.clone();
        (manager.store)
            .write(move |db| seeds::bare_execution(db, execution, &id, state))
            .await
            .unwrap();
        assert_eq!(
            manager
                .spaces
                .workspace_by_id(&workspace.id)
                .await
                .unwrap()
                .running,
            running
        );
        assert_eq!(
            manager.spaces.list_workspaces().await.unwrap()[0].running,
            running
        );
    }
    manager.store.shutdown().await;
}
