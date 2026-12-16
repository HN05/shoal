use crate::stand_in::Fixture;
use shoal_core::test_support::repository;
use shoal_protocol::model::WorktreeSelector;

#[tokio::test]
async fn a_worktree_is_found_by_its_number_and_by_a_directory_inside_it() {
    let manager = Fixture::new().await;
    let path = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    let worktree = &workspace.repository.worktree;
    let inside = workspace.path.join("src");

    let by_number = (manager.spaces)
        .selected_worktree(&WorktreeSelector::Number(worktree.number))
        .unwrap();
    let containing = manager.spaces.worktree_containing(&inside).unwrap();

    assert_eq!(
        (&by_number.id, &containing.id),
        (&worktree.id, &worktree.id)
    );
    assert!(manager.spaces.worktree_containing(&path).is_none());
    let missing = WorktreeSelector::Number((worktree.number.get() + 1).into());
    assert!(manager.spaces.selected_worktree(&missing).is_err());
}
