use crate::{
    daemon::test_support::{manager, repository},
    removal::{InspectionPolicy, UnsavedWork},
};
use shoal_protocol::space_names::SpaceSelector;

#[tokio::test]
async fn a_removed_space_s_id_names_the_repository_removed_with_it() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let removed = manager
        .create_workspace(&repo.id, "removed".into(), None, None, None)
        .await
        .unwrap();
    let taken = manager
        .create_workspace(&repo.id, "taken".into(), None, None, None)
        .await
        .unwrap();
    let chat = manager
        .start_reader(
            &SpaceSelector::id(&taken.id),
            "below".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let removed = SpaceSelector::id(&removed.id);
    (manager.spaces.remove_selected(
        &*manager,
        &removed,
        UnsavedWork::default(),
        InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();
    manager
        .repositories
        .remove(
            &*manager,
            &repo.id,
            shoal_repositories::ForeignWorktrees::Refuse,
        )
        .await
        .unwrap();

    let refused = manager
        .spaces
        .space(&removed)
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains("was removed"), "{refused}");
    assert!(!refused.contains("repository"), "{refused}");
    let refused = manager
        .spaces
        .space_by_id(&taken.id)
        .await
        .unwrap_err()
        .to_string();
    let repository = format!("removed with its repository {}", repo.id);
    assert!(refused.contains(&repository), "{refused}");
    let refused = manager.spaces.workspace_by_id(&taken.id).await.unwrap_err();
    assert!(refused.to_string().contains(&repository), "{refused}");
    // A chat below goes with the repository too.
    let refused = manager
        .spaces
        .space_by_id(&chat.id)
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains(&repository), "{refused}");
}
