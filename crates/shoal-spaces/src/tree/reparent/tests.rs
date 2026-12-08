use crate::stand_in::Fixture;
use shoal_core::test_support::repository;
use shoal_ids::space_ids::SpaceId;

use crate::model::Workspace;
use shoal_protocol::space_names::SpaceSelector;

/// A workspace `root`, `middle` below it and `leaf` below `middle`, and a
/// top-level workspace `other`.
async fn tree(manager: &Fixture) -> [Workspace; 4] {
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let root = manager
        .create_workspace(&repo.id, "root".into(), None, None, None)
        .await
        .unwrap();
    let other = manager
        .create_workspace(&repo.id, "other".into(), None, None, None)
        .await
        .unwrap();
    let middle = child(manager, &root, "middle").await;
    let leaf = child(manager, &middle, "leaf").await;
    [root, middle, leaf, other]
}

async fn child(manager: &Fixture, parent: &Workspace, name: &str) -> Workspace {
    let parent = SpaceSelector::id(&parent.id);
    (manager
        .spaces
        .create_child(&**manager, &parent, name.into(), None, Default::default()))
    .await
    .unwrap()
}

async fn parent_of(manager: &Fixture, id: &SpaceId) -> Option<SpaceId> {
    let workspace = manager.spaces.workspace_by_id(id).await.unwrap();
    workspace.parent.map(|parent| parent.id)
}

#[tokio::test]
async fn a_space_moves_below_another_with_the_spaces_below_it() {
    let manager = Fixture::new().await;
    let [root, middle, leaf, other] = tree(&manager).await;

    let moved = (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &SpaceId::root())
        .await
        .unwrap();

    assert!(moved.changed);
    assert_eq!(moved.from.map(|from| from.id), Some(root.id));
    assert_eq!(moved.to.map(|to| to.id), Some(other.id.clone()));
    assert_eq!(parent_of(&manager, &middle.id).await, Some(other.id));
    assert_eq!(parent_of(&manager, &leaf.id).await, Some(middle.id));
}

#[tokio::test]
async fn space_0_as_the_parent_makes_the_space_top_level() {
    let manager = Fixture::new().await;
    let [_, middle, ..] = tree(&manager).await;

    let moved = (manager.spaces)
        .reparent(&*manager, &middle.id, &SpaceId::root(), &SpaceId::root())
        .await
        .unwrap();

    assert_eq!(moved.to, None);
    assert_eq!(parent_of(&manager, &middle.id).await, None);
}

#[tokio::test]
async fn a_space_already_below_the_parent_stays_unchanged() {
    let manager = Fixture::new().await;
    let [root, middle, ..] = tree(&manager).await;

    let moved = (manager.spaces)
        .reparent(&*manager, &middle.id, &root.id, &SpaceId::root())
        .await
        .unwrap();

    assert!(!moved.changed);
    assert_eq!(parent_of(&manager, &middle.id).await, Some(root.id));
}

#[tokio::test]
async fn a_space_never_goes_below_itself_or_a_space_below_it() {
    let manager = Fixture::new().await;
    let [root, middle, leaf, _] = tree(&manager).await;

    for below in [&root, &middle, &leaf] {
        let refused = (manager.spaces)
            .reparent(&*manager, &root.id, &below.id, &SpaceId::root())
            .await;
        assert!(refused.is_err(), "{} took its own ancestor", below.name);
    }
    assert_eq!(parent_of(&manager, &root.id).await, None);
}

#[tokio::test]
async fn a_removal_of_the_new_parent_refuses_the_move() {
    let manager = Fixture::new().await;
    let [root, middle, _, other] = tree(&manager).await;
    let _removing = manager.spaces.space_removals.reserve(&other.id).unwrap();

    let refused = (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &SpaceId::root())
        .await
        .expect_err("a removal holds the new parent");

    let refusal = refused.to_string();
    assert!(refusal.contains("removal"), "{refusal}");
    assert_eq!(parent_of(&manager, &middle.id).await, Some(root.id));
}

#[tokio::test]
async fn a_move_of_the_space_refuses_the_reparent() {
    let manager = Fixture::new().await;
    let [root, middle, _, other] = tree(&manager).await;
    let moving = middle.id.clone();
    (manager.spaces.store)
        .write(move |tx| shoal_store::test_support::seeds::moving(tx, &moving))
        .await
        .unwrap();

    let refused = (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &SpaceId::root())
        .await
        .expect_err("a move holds the space");

    let refusal = refused.to_string();
    assert!(refusal.contains("move"), "{refusal}");
    assert_eq!(parent_of(&manager, &middle.id).await, Some(root.id));
}

#[tokio::test]
async fn a_space_moved_out_survives_its_old_parent_s_removal() {
    let manager = Fixture::new().await;
    let [root, middle, leaf, other] = tree(&manager).await;
    (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &SpaceId::root())
        .await
        .unwrap();

    let snapshot = (manager.spaces)
        .cleanup_snapshot(&*manager, &root.id)
        .await
        .unwrap()
        .unwrap();
    (manager.spaces)
        .remove_for_disk_space(&*manager, &SpaceSelector::id(&root.id), snapshot)
        .await
        .unwrap();

    assert!(manager.spaces.find_space(&root.id).await.unwrap().is_none());
    for kept in [&middle, &leaf] {
        let found = manager.spaces.find_space(&kept.id).await.unwrap();
        assert!(found.is_some(), "{} went with its old parent", kept.name);
    }
}
