use std::path::{Path, PathBuf};

use crate::{scope::Caller, stand_in::Fixture};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId, worktree_ids::WorktreeId};
use shoal_protocol::{edits::CheckedWrites, model::Access};

/// The repository of later [`Fixture::workspace`]s, and its checkout.
async fn checkout(fixture: &Fixture) -> (RepositoryId, PathBuf) {
    let path = fixture.root.path().join("checkout");
    std::fs::create_dir_all(&path).unwrap();
    (fixture.repository_at("repo", &path).await, path)
}

async fn checked(fixture: &Fixture, space: &SpaceId, paths: &[&Path]) -> CheckedWrites {
    let caller = Caller::of_space(space.clone());
    let paths = paths.iter().map(|path| path.to_path_buf()).collect();
    (fixture.coordination)
        .check_writes(&*fixture.daemon, &caller, paths)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_space_without_a_worktree_writes_nothing_in_its_checkout() {
    let fixture = Fixture::new().await;
    let (repository, checkout) = checkout(&fixture).await;
    let chat = fixture
        .chat("chat", "worker", Some(&repository), None)
        .await;
    let (new, outside) = (
        checkout.join("src/new.rs"),
        fixture.root.path().join("note"),
    );
    let refused = checked(&fixture, &chat.id, &[&outside, &new]).await;
    assert_eq!(refused.refused, Some(new));
    assert_eq!(refused.worktree, None);
    let around = outside.join("../checkout/lib.rs");
    let refused = checked(&fixture, &chat.id, &[&around]).await;
    assert_eq!(refused.refused, Some(around));
    let allowed = checked(&fixture, &chat.id, &[&outside]).await;
    assert_eq!(allowed, CheckedWrites::default());
}

#[tokio::test]
async fn a_space_that_added_its_worktree_still_writes_nothing_in_the_checkout() {
    let fixture = Fixture::new().await;
    let (_, checkout) = checkout(&fixture).await;
    let workspace = fixture.workspace("work", None).await;
    let file = checkout.join("lib.rs");
    let refused = checked(&fixture, &workspace.id, &[&file]).await;
    assert_eq!(refused.refused, Some(file));
    assert_eq!(refused.worktree.as_ref(), Some(&workspace.path));
    let own = workspace.path.join("lib.rs");
    let allowed = checked(&fixture, &workspace.id, &[&own]).await;
    assert_eq!(allowed, CheckedWrites::default());
}

#[tokio::test]
async fn a_worktree_inside_the_checkout_is_not_part_of_it() {
    let fixture = Fixture::new().await;
    let (repository, checkout) = checkout(&fixture).await;
    let inside = fixture.workspace("checkout/worktrees/fix", None).await;
    let chat = fixture
        .chat("chat", "worker", Some(&repository), None)
        .await;
    let file = inside.path.join("lib.rs");
    let allowed = checked(&fixture, &chat.id, &[&file]).await;
    assert_eq!(allowed, CheckedWrites::default());

    let held = checkout.join("worktrees/held");
    let file = held.join("lib.rs");
    let refused = checked(&fixture, &chat.id, &[&file]).await;
    assert_eq!(refused.refused.as_ref(), Some(&file));
    let worktree = WorktreeId::from("held".to_owned());
    fixture.accesses_at(&chat.id, &worktree, &held, (Access::Write, true));
    let allowed = checked(&fixture, &chat.id, &[&file]).await;
    assert_eq!(allowed, CheckedWrites::default());
}
