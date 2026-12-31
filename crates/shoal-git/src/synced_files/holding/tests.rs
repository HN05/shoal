use std::fs;

use super::*;
use crate::synced_files::scan;
use crate::test_support::{git, repository_with};

fn reachable(repo: &Path, reference: &str) -> String {
    git(repo, &["rev-list", "--objects", reference])
}

#[tokio::test]
async fn a_held_tree_and_the_one_it_replaced_stay_reachable_until_the_next_hold() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository_with(root.path(), "repo", &[("a", "1\n")]);
    let reference = "refs/shoal/sync/w/home";
    let mut trees = Vec::new();
    for content in ["2\n", "3\n", "4\n"] {
        fs::write(repo.join("a"), content).unwrap();
        trees.push(scan(&repo).await.unwrap().tree);
    }

    hold(&repo, reference, &trees[0], None).await.unwrap();
    hold(&repo, reference, &trees[1], Some(&trees[0]))
        .await
        .unwrap();
    let both = reachable(&repo, reference);
    hold(&repo, reference, &trees[2], Some(&trees[1]))
        .await
        .unwrap();
    let after = reachable(&repo, reference);

    assert!(
        both.contains(&trees[0]) && both.contains(&trees[1]),
        "{both}"
    );
    assert!(
        after.contains(&trees[1]) && after.contains(&trees[2]),
        "{after}"
    );
    assert!(!after.contains(&trees[0]), "{after}");
}

#[tokio::test]
async fn held_refs_lists_each_ref_under_a_prefix_with_its_commit() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository_with(root.path(), "repo", &[("a", "1\n")]);
    let tree = scan(&repo).await.unwrap().tree;
    hold(&repo, "refs/shoal/sync/w/home", &tree, None)
        .await
        .unwrap();
    hold(&repo, "refs/shoal/other/w", &tree, None)
        .await
        .unwrap();

    let held = held_refs(&repo, "refs/shoal/sync/").await.unwrap();

    let commit = git(&repo, &["rev-parse", "refs/shoal/sync/w/home"]);
    let [only] = held.as_slice() else {
        panic!("{held:?}");
    };
    assert_eq!(only.reference, "refs/shoal/sync/w/home");
    assert_eq!(only.commit.as_str(), commit.trim());
    assert!(only.committed > 0);
}
