use shoal_protocol::space_names::SpaceSelector;

use crate::model::Access;
use crate::protocol::CreationOptions;
use crate::stand_in::Fixture;

#[tokio::test]
async fn a_workspace_adds_a_worktree_it_writes_and_holds_waiting_for_its_setup() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let space = (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap();

    let added = (manager.spaces)
        .add_held_worktree(
            &*manager,
            &SpaceSelector::id(&space.id),
            "second".into(),
            None,
            CreationOptions::default(),
        )
        .await
        .unwrap();

    let worktree = &added.repository.worktree.id;
    assert_eq!(added.id, space.id);
    assert_ne!(worktree, &space.repository.worktree.id);
    assert!(added.checkout.is_pending(), "its preparation creates it");
    let state = manager.store.state();
    let own = shoal_store::spaces::worktree_of(&state, &space.id);
    assert_eq!(own.as_ref(), Some(&space.repository.worktree.id));
    let accesses = crate::accesses::records::accessors(&state, worktree);
    assert!(
        matches!(accesses.as_slice(),
            [access] if access.space == space.id && access.hold && access.access == Access::Write),
        "{accesses:?}"
    );
}

#[tokio::test]
async fn a_chat_adds_no_worktree_yet() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let chat = manager.chat("talk", "chat", Some(&repository), None).await;

    let refused = (manager.spaces)
        .add_held_worktree(
            &*manager,
            &SpaceSelector::id(&chat.id),
            "second".into(),
            None,
            CreationOptions::default(),
        )
        .await;

    let error = format!("{:#}", refused.unwrap_err());
    assert!(error.contains("works in no worktree"), "{error}");
}

#[tokio::test]
async fn a_space_being_removed_adds_no_worktree() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let space = (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap();
    let _removal = manager.spaces.space_removals.reserve(&space.id).unwrap();

    let refused = (manager.spaces)
        .add_held_worktree(
            &*manager,
            &SpaceSelector::id(&space.id),
            "second".into(),
            None,
            CreationOptions::default(),
        )
        .await;

    let error = format!("{:#}", refused.unwrap_err());
    assert!(error.contains("topic is being removed"), "{error}");
    let state = manager.store.state();
    let accesses = crate::accesses::records::of(&state, &space.id);
    assert!(
        matches!(accesses.as_slice(),
            [own] if own.worktree.id == space.repository.worktree.id),
        "{accesses:?}"
    );
}

#[tokio::test]
async fn a_space_adds_two_worktrees_at_once() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let space = (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap();
    let selector = SpaceSelector::id(&space.id);
    let add = |name: &str| {
        let options = CreationOptions {
            skip_setup: true,
            ..Default::default()
        };
        (manager.spaces).add_held_worktree(&*manager, &selector, name.into(), None, options)
    };

    let (first, second) = tokio::join!(add("first"), add("second"));

    let (first, second) = (first.unwrap(), second.unwrap());
    assert_ne!(first.repository.worktree.id, second.repository.worktree.id);
}
