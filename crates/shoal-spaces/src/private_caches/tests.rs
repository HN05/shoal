use crate::removal::{InspectionPolicy, UnsavedWork};
use crate::stand_in::Fixture;
use shoal_core::caches::{self, Layout};
use shoal_core::config::repo::{Cache, CacheAccess};
use shoal_protocol::space_names::SpaceSelector;
use std::collections::BTreeMap;
use std::fs;

#[tokio::test]
async fn removing_a_worktree_deletes_its_cache_copies_and_the_sweep_takes_orphans() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let create = |branch: &str| {
        let manager = &manager;
        let (repository, branch) = (repository.id.clone(), branch.to_owned());
        async move {
            let created = manager.create_workspace(&repository, branch, None, None, None);
            created.await.unwrap()
        }
    };
    let (kept, removed) = (create("kept").await, create("removed").await);
    let layout = Layout::of(&repository);
    let copy_of = |worktree| layout.private(worktree).join("frontend");
    let gone = "gone".to_owned().into();
    let orphan = copy_of(&gone);
    let frontend = Cache {
        access: CacheAccess::Copy,
        ..Cache::default()
    };
    let caches = BTreeMap::from([("frontend".to_owned(), frontend)]);
    for worktree in [
        &kept.repository.worktree.id,
        &removed.repository.worktree.id,
        &gone,
    ] {
        caches::directories(&repository, &caches, Some(worktree)).unwrap();
        fs::write(copy_of(worktree).join("output"), "built\n").unwrap();
    }

    let selector = SpaceSelector::id(&removed.id);
    (manager.spaces)
        .remove_selected(
            &*manager,
            &selector,
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    let removed_copies = layout.private(&removed.repository.worktree.id);
    assert!(!removed_copies.exists(), "{}", removed_copies.display());
    assert!(orphan.exists(), "removal leaves other worktrees' copies");

    manager
        .spaces
        .sweep_private_caches(&*manager)
        .await
        .unwrap();

    assert!(!orphan.exists(), "{}", orphan.display());
    let kept_copy = copy_of(&kept.repository.worktree.id).join("output");
    assert_eq!(fs::read_to_string(kept_copy).unwrap(), "built\n");
}
