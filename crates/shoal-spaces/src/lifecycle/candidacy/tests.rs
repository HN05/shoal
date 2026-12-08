use crate::model::CleanupReason;
use crate::process::DirectoryUsers;
use crate::stand_in::Fixture;

#[tokio::test]
async fn idle_cleanup_keeps_a_space_until_the_spaces_below_it_go() {
    let manager = Fixture::new().await;
    let lead = manager.chat("lead", "chat", None, None).await;
    let middle = manager.chat("middle", "chat", None, Some(&lead.id)).await;
    let worker = manager.chat("worker", "chat", None, Some(&middle.id)).await;
    let candidacy = async |id| {
        let candidacy = manager.spaces.cleanup_candidacy(&*manager, id).await;
        candidacy.unwrap().err()
    };
    assert_eq!(candidacy(&lead.id).await, Some(CleanupReason::SpacesBelow));
    assert_eq!(candidacy(&worker.id).await, None);
    let selected = shoal_protocol::space_names::SpaceSelector::id(&middle.id);
    (manager.spaces)
        .remove_selected(
            &*manager,
            &selected,
            crate::removal::UnsavedWork::default(),
            crate::removal::InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert_eq!(candidacy(&lead.id).await, None);
}

#[tokio::test]
async fn the_spaces_a_cleanup_run_removes_first_no_longer_keep_their_parent() {
    let manager = Fixture::new().await;
    let lead = manager.chat("lead", "chat", None, None).await;
    let worker = manager.chat("worker", "chat", None, Some(&lead.id)).await;
    let space = manager.spaces.find_space(&lead.id).await.unwrap().unwrap();
    let users = DirectoryUsers::default();
    let candidacy = async |gone| {
        let candidacy = manager
            .spaces
            .idle_candidacy(&*manager, &space, &users, gone);
        candidacy.await.unwrap().err()
    };
    assert_eq!(candidacy(&[]).await, Some(CleanupReason::SpacesBelow));
    assert_eq!(candidacy(std::slice::from_ref(&worker.id)).await, None);
}
