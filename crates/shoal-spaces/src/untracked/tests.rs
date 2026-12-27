use crate::git;
use crate::untracked::*;
use std::collections::HashSet;
use std::path::PathBuf;

#[test]
fn untracked_leaves_out_the_checkout_tracked_worktrees_and_shoals_own() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    let tree = |path: PathBuf| git::Worktree {
        path,
        branch: None,
        prunable: false,
        locked: false,
    };
    let seed_paths = [
        root.join(".seed/caches/target/worktree"),
        root.join(".seed/caches/node/worktree"),
    ];
    let owned = OwnedWorktrees {
        tracked: HashSet::from([root.join("tracked")]),
        seeds: Vec::new(),
    };
    let trees = [
        tree(root.join(".checkout")),
        tree(root.join("tracked")),
        tree(root.join("stray")),
        tree(dir.path().join("elsewhere")),
    ];
    let checkout = root.join(".checkout");
    assert_eq!(
        owned
            .untracked(&checkout, &root, &trees)
            .collect::<Vec<_>>(),
        [root.join("stray").as_path()]
    );
    let trees = seed_paths.clone().map(tree);
    assert_eq!(
        owned.untracked(&checkout, &root, &trees).count(),
        2,
        "an unverified seed path counts as untracked"
    );
    let verified = OwnedWorktrees {
        seeds: seed_paths.to_vec(),
        ..owned
    };
    assert_eq!(verified.untracked(&checkout, &root, &trees).count(), 0);
}

#[tokio::test]
async fn a_worktree_a_space_holds_is_tracked() {
    let manager = crate::stand_in::Fixture::supplying(crate::stand_in::CONFIG, |supplied| {
        supplied.alone();
    })
    .await;
    let repository = manager.repository("repo").await;
    let holder = (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap();
    let new = crate::workspace::NewWorkspace {
        held_by: Some(crate::workspace::Holder {
            space: holder.id.clone(),
            access: crate::model::Access::Write,
            hold: Some(crate::model::WorktreeHold::default()),
            builds_on: None,
            replica: None,
        }),
        options: crate::protocol::CreationOptions {
            skip_setup: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let held = (manager.spaces)
        .create_workspace_with(&*manager, &repository.id, "held".into(), None, new)
        .await
        .unwrap();

    let owned = (manager.spaces)
        .owned_worktrees(&*manager, &repository, &repository.workspaces_dir)
        .await
        .unwrap();

    assert!(owned.tracked.contains(&held.path), "{:?}", owned.tracked);
}
