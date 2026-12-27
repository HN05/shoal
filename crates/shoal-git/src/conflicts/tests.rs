use std::fs;

use shoal_refs::CommitId;

use crate::test_support::{commit, git, git_with_identity, repository};

#[tokio::test]
async fn a_conflicted_merge_lists_its_conflicted_paths() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    fs::write(repo.join("untouched"), "untouched\n").unwrap();
    commit(&repo, "untouched");
    git(&repo, &["switch", "-q", "-c", "other"]);
    fs::write(repo.join("tracked"), "other\n").unwrap();
    commit(&repo, "tracked");
    git(&repo, &["switch", "-q", "main"]);
    fs::write(repo.join("tracked"), "main\n").unwrap();
    commit(&repo, "tracked");
    let rev = |name| CommitId::from(git(&repo, &["rev-parse", name]).trim());
    let (main, other) = (rev("main"), rev("other"));
    let paths = super::merge_conflicts(&repo, &main, &other).await.unwrap();
    assert_eq!(paths, ["tracked"]);

    let objects = repo.join(".git/objects");
    fs::rename(&objects, root.path().join("objects")).unwrap();
    fs::create_dir(&objects).unwrap();
    let again = super::merge_conflicts(&repo, &main, &other).await.unwrap();
    assert_eq!(again, paths, "the same commits are not merged again");

    fs::remove_dir(&objects).unwrap();
    fs::rename(root.path().join("objects"), &objects).unwrap();
    fs::create_dir_all(repo.join(".git/info")).unwrap();
    fs::write(repo.join(".git/info/attributes"), "tracked merge=union\n").unwrap();
    let merged = super::merge_conflicts(&repo, &main, &other).await.unwrap();
    assert!(merged.is_empty(), "new attributes merge again: {merged:?}");
}

#[tokio::test]
async fn a_path_the_target_took_from_head_is_not_changed_on_both_sides() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    git(&repo, &["switch", "-q", "-c", "branch"]);
    fs::write(repo.join("taken"), "branch\n").unwrap();
    commit(&repo, "taken");
    let taken = git(&repo, &["rev-parse", "HEAD"]);
    fs::write(repo.join("bumped"), "8\n").unwrap();
    commit(&repo, "bumped");
    git(&repo, &["switch", "-q", "main"]);
    // The default branch takes `taken` under a new commit, as a rebase merge does.
    git_with_identity(&repo, &["cherry-pick", taken.trim()]);
    // Its own bump picks the same number, which a merge of the two repeats.
    fs::write(repo.join("bumped"), "8\n").unwrap();
    git(&repo, &["add", "bumped"]);
    git_with_identity(&repo, &["commit", "-qm", "Bump on main"]);
    let patterns = ["*".to_owned()];
    let changed = super::changed_on_both_sides(&repo, "branch", "main", &patterns)
        .await
        .unwrap();
    assert_eq!(changed, ["bumped"]);
}

#[tokio::test]
async fn a_path_both_sides_changed_is_left_out_once_the_target_has_heads_changes() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    git(&repo, &["switch", "-q", "-c", "branch"]);
    fs::write(repo.join("bumped"), "8\n").unwrap();
    commit(&repo, "bumped");
    fs::write(repo.join("work"), "work\n").unwrap();
    commit(&repo, "work");
    git(&repo, &["switch", "-q", "main"]);
    let patterns = ["bumped".to_owned()];
    let unless_merged = |target: &'static str| {
        let repo = repo.clone();
        let patterns = patterns.clone();
        async move {
            super::changed_on_both_sides_unless_merged(&repo, "branch", target, &patterns)
                .await
                .unwrap()
        }
    };
    git(&repo, &["switch", "-q", "-c", "other"]);
    fs::write(repo.join("bumped"), "8\n").unwrap();
    git(&repo, &["add", "bumped"]);
    git_with_identity(&repo, &["commit", "-qm", "Bump on its own"]);
    fs::write(repo.join("tracked"), "other\n").unwrap();
    commit(&repo, "tracked");
    assert_eq!(unless_merged("other").await, ["bumped"]);

    git(&repo, &["switch", "-q", "main"]);
    // A squash merge gives the branch's change a commit of its own.
    git(&repo, &["merge", "-q", "--squash", "branch"]);
    git_with_identity(&repo, &["commit", "-qm", "Squashed branch"]);
    fs::write(repo.join("tracked"), "main\n").unwrap();
    commit(&repo, "tracked");
    assert!(unless_merged("main").await.is_empty());
}

#[tokio::test]
async fn the_paths_two_commits_differ_in_are_listed_with_those_deleted() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let start = git(&repo, &["rev-parse", "HEAD"]);
    fs::create_dir(repo.join("src")).unwrap();
    fs::write(repo.join("src/work"), "work\n").unwrap();
    commit(&repo, "src/work");
    git(&repo, &["rm", "-q", "tracked"]);
    commit(&repo, "tracked");
    let changed = super::changed_between(&repo, start.trim(), "HEAD")
        .await
        .unwrap();
    assert_eq!(changed.paths, ["src/work", "tracked"]);
    assert_eq!(changed.deleted, ["tracked"]);
}

#[tokio::test]
async fn a_submodule_update_is_listed_though_the_config_hides_it() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let start = git(&repo, &["rev-parse", "HEAD"]);
    let start = start.trim();
    git(&repo, &["config", "diff.ignoreSubmodules", "all"]);
    // A gitlink names a commit of another repository; this one's own will do.
    let entry = format!("160000,{start},sub");
    git(&repo, &["update-index", "--add", "--cacheinfo", &entry]);
    git_with_identity(&repo, &["commit", "-qm", "Add sub"]);
    let changed = super::changed_between(&repo, start, "HEAD").await.unwrap();
    assert_eq!(changed.paths, ["sub"]);
}
