use crate::daemon::test_support::{manager, repository};
use shoal_protocol::space_names::SpaceSelector;

#[tokio::test]
async fn converting_a_read_workspace_into_a_chat_keeps_its_reader_reading_nothing() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "fix-login".into(), None, None, None)
        .await
        .unwrap();
    let reader = manager
        .start_reader(
            &SpaceSelector::id(&workspace.id),
            "review".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let converted = crate::daemon::conversions::pending::ConvertedChat {
        agent: "claude".into(),
        execution: shoal_ids::execution_ids::ExecutionId::generate(),
        origin: None,
        mode: crate::model::chat_mode(),
        narrowing: Default::default(),
    };
    (manager
        .spaces
        .convert_worktree_to_chat(&*manager, &workspace.id, &converted))
    .await
    .unwrap();

    let reader = manager.spaces.space_by_id(&reader.id).await.unwrap();
    let reads =
        (reader.accesses.iter()).filter(|access| access.access == crate::model::Access::Read);
    assert_eq!(reads.count(), 0, "{:?}", reader.accesses);
}
