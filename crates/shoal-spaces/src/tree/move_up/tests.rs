use crate::stand_in::Fixture;
use shoal_core::test_support::repository;

use crate::model::{SpaceRef, Workspace};
use shoal_protocol::space_names::SpaceSelector;

async fn tree(manager: &Fixture, root_dir: &std::path::Path) -> [Workspace; 3] {
    let checkout = repository(root_dir, "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let root = manager
        .create_workspace(&repo.id, "root".into(), None, None, None)
        .await
        .unwrap();
    let middle = child(manager, &root, "middle", None).await;
    let leaf = child(manager, &middle, "leaf", Some("middle")).await;
    [root, middle, leaf]
}

async fn child(manager: &Fixture, parent: &Workspace, name: &str, base: Option<&str>) -> Workspace {
    let parent = SpaceSelector::id(&parent.id);
    let base = base.map(str::to_owned);
    (manager
        .spaces
        .create_child(&**manager, &parent, name.into(), base, Default::default()))
    .await
    .unwrap()
}

async fn lift(manager: &Fixture, space: &Workspace) -> anyhow::Result<SpaceRef> {
    let spaces = &manager.spaces;
    let held = [
        spaces.space_removals.clone(),
        spaces.completed_owners.clone(),
    ];
    let id = space.id.clone();
    (spaces.store)
        .write(move |tx| super::move_up(tx, &id, &held))
        .await
}

#[tokio::test]
async fn a_child_of_a_top_level_space_moves_to_the_top_level() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let [_, middle, _] = tree(&manager, temp.path()).await;

    let above = lift(&manager, &middle).await.unwrap();

    assert!(above.id.is_root(), "{above:?}");
    let middle = manager.spaces.workspace_by_id(&middle.id).await.unwrap();
    assert_eq!(middle.parent, Some(above));
    let top = lift(&manager, &middle).await;
    assert!(top.is_err(), "a top-level space has no level above it");
}
