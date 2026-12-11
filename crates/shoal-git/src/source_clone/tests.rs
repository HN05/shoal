use std::{fs, path::PathBuf};

use super::*;
use crate::test_support::{git, repository, set_config};

fn commit(repo: &Path, file: &str, contents: &str) {
    fs::write(repo.join(file), contents).unwrap();
    git(repo, &["add", file]);
    git(repo, &["commit", "-q", "-m", file]);
}

#[tokio::test]
async fn a_clone_follows_its_remote_branch() {
    let root = tempfile::tempdir().unwrap();
    let remote = repository(root.path(), "remote");
    let url = remote.to_str().unwrap();
    let clone = root.path().join("clone");
    super::clone(url, None, &clone).await.unwrap();
    assert!(is_clone_of(&clone, url, None).await.unwrap());
    assert_eq!(fetch(&clone).await.unwrap(), None);

    commit(&remote, "SKILL.md", "new");
    fs::write(clone.join("stray"), "left by hand").unwrap();
    let fetched = fetch(&clone).await.unwrap().expect("the branch moved");
    check_out(&clone, &fetched).await.unwrap();
    assert_eq!(fs::read_to_string(clone.join("SKILL.md")).unwrap(), "new");
    assert!(!clone.join("stray").exists());
    assert_eq!(fetch(&clone).await.unwrap(), None);
}

#[tokio::test]
async fn a_clone_records_the_branch_it_was_made_for() {
    let root = tempfile::tempdir().unwrap();
    let remote = repository(root.path(), "remote");
    git(&remote, &["branch", "release"]);
    let url = remote.to_str().unwrap();
    let clone = root.path().join("clone");
    let release = BranchName::from("release");
    super::clone(url, Some(&release), &clone).await.unwrap();
    assert!(is_clone_of(&clone, url, Some(&release)).await.unwrap());
    assert!(!is_clone_of(&clone, url, None).await.unwrap());
    assert!(
        !is_clone_of(&clone, "https://example.com/other", Some(&release))
            .await
            .unwrap()
    );
}

/// A bare remote made from a new repository, with a clone of it.
async fn bare_remote_and_clone(root: &Path) -> (PathBuf, PathBuf) {
    let work = repository(root, "work");
    let remote = root.join("remote.git");
    git(
        root,
        &[
            "clone",
            "-q",
            "--bare",
            work.to_str().unwrap(),
            remote.to_str().unwrap(),
        ],
    );
    let clone = identified_clone(&remote, &root.join("clone")).await;
    (remote, clone)
}

/// A clone of `remote` at `path` that commits as the test's identity.
async fn identified_clone(remote: &Path, path: &Path) -> PathBuf {
    super::clone(remote.to_str().unwrap(), None, path)
        .await
        .unwrap();
    set_config(
        path,
        &[
            ("user.name", "Shoal Test"),
            ("user.email", "shoal@example.invalid"),
        ],
    );
    path.to_owned()
}

/// Commit `file` with `contents` in an edit worktree of `clone` and push it.
async fn edit(clone: &Path, worktree: &Path, file: &str, contents: &str) -> Pushed {
    let commit = head(clone).await.unwrap();
    add_edit_worktree(clone, worktree, &commit).await.unwrap();
    fs::write(worktree.join(file), contents).unwrap();
    assert!(commit_path(worktree, file, file).await.unwrap());
    let branch = followed_branch(clone).await.unwrap();
    push(worktree, &branch).await.unwrap()
}

#[tokio::test]
async fn an_edit_reaches_the_remote_and_the_clones_next_fetch() {
    let root = tempfile::tempdir().unwrap();
    let (remote, clone) = bare_remote_and_clone(root.path()).await;
    let worktree = root.path().join("edit");
    let Pushed::Done(commit) = edit(&clone, &worktree, "SKILL.md", "added").await else {
        panic!("the push was rejected");
    };
    assert_eq!(git(&remote, &["rev-parse", "HEAD"]).trim(), commit.as_str());
    assert!(
        !clone.join("SKILL.md").exists(),
        "the clone moved before a fetch"
    );
    assert_eq!(fetch(&clone).await.unwrap(), Some(commit));
}

#[tokio::test]
async fn nothing_to_commit_commits_nothing() {
    let root = tempfile::tempdir().unwrap();
    let (_remote, clone) = bare_remote_and_clone(root.path()).await;
    let worktree = root.path().join("edit");
    let commit = head(&clone).await.unwrap();
    add_edit_worktree(&clone, &worktree, &commit).await.unwrap();
    assert!(
        !commit_path(&worktree, "tracked", "no change")
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn a_push_behind_the_remote_is_rejected_until_rebased() {
    let root = tempfile::tempdir().unwrap();
    let (remote, clone) = bare_remote_and_clone(root.path()).await;
    let other = identified_clone(&remote, &root.path().join("other")).await;
    let theirs = edit(&other, &root.path().join("theirs"), "a", "a").await;
    assert!(matches!(theirs, Pushed::Done(_)), "{theirs:?}");
    let worktree = root.path().join("ours");
    assert_eq!(edit(&clone, &worktree, "b", "b").await, Pushed::Rejected);
    let branch = followed_branch(&clone).await.unwrap();
    let base = head(&clone).await.unwrap();
    let onto = fetch_followed(&worktree, &branch).await.unwrap();
    rebase_unless_changed(&worktree, &onto, &base, "b")
        .await
        .unwrap();
    assert!(matches!(
        push(&worktree, &branch).await.unwrap(),
        Pushed::Done(_)
    ));
}

#[test]
fn only_a_refused_ref_counts_as_rejected() {
    let refused = "To /remote.git\n!\tHEAD:refs/heads/main\t[rejected] (fetch first)\nDone\n";
    assert!(rejected(refused));
    let pushed = "To /remote.git\n \tHEAD:refs/heads/main\t1234..5678\nDone\n";
    assert!(!rejected(pushed));
    let hook =
        "To /remote.git\n!\tHEAD:refs/heads/main\t[remote rejected] (pre-receive hook declined)\n";
    assert!(!rejected(hook));
}

#[tokio::test]
async fn an_ignored_file_of_the_edit_is_committed() {
    let root = tempfile::tempdir().unwrap();
    let (_remote, clone) = bare_remote_and_clone(root.path()).await;
    let worktree = root.path().join("edit");
    let commit = head(&clone).await.unwrap();
    add_edit_worktree(&clone, &worktree, &commit).await.unwrap();
    fs::write(worktree.join(".gitignore"), "*.py\n").unwrap();
    fs::create_dir(worktree.join("notes")).unwrap();
    fs::write(worktree.join("notes/helper.py"), "print()").unwrap();
    assert!(commit_path(&worktree, "notes", "Add notes").await.unwrap());
    let committed = git(&worktree, &["show", "--name-only", "--format=", "HEAD"]);
    assert!(committed.contains("notes/helper.py"), "{committed}");
}

#[tokio::test]
async fn a_remote_change_to_the_edited_path_refuses_the_rebase() {
    let root = tempfile::tempdir().unwrap();
    let (remote, clone) = bare_remote_and_clone(root.path()).await;
    let other = identified_clone(&remote, &root.path().join("other")).await;
    let theirs = edit(&other, &root.path().join("theirs"), "notes", "theirs").await;
    assert!(matches!(theirs, Pushed::Done(_)), "{theirs:?}");
    let worktree = root.path().join("ours");
    assert_eq!(
        edit(&clone, &worktree, "notes", "ours").await,
        Pushed::Rejected
    );
    let branch = followed_branch(&clone).await.unwrap();
    let base = head(&clone).await.unwrap();
    let onto = fetch_followed(&worktree, &branch).await.unwrap();
    let refusal = rebase_unless_changed(&worktree, &onto, &base, "notes")
        .await
        .unwrap_err();
    assert!(
        format!("{refusal:#}").contains("since this change was planned"),
        "{refusal:#}"
    );
}

#[tokio::test]
async fn a_fetch_between_the_check_and_the_rebase_moves_neither() {
    let root = tempfile::tempdir().unwrap();
    let (remote, clone) = bare_remote_and_clone(root.path()).await;
    let other = identified_clone(&remote, &root.path().join("other")).await;
    let theirs = edit(&other, &root.path().join("theirs"), "a", "a").await;
    assert!(matches!(theirs, Pushed::Done(_)), "{theirs:?}");
    let worktree = root.path().join("ours");
    assert_eq!(
        edit(&clone, &worktree, "notes", "ours").await,
        Pushed::Rejected
    );
    let branch = followed_branch(&clone).await.unwrap();
    let base = head(&clone).await.unwrap();
    let onto = fetch_followed(&worktree, &branch).await.unwrap();

    let fetched = fetch(&other).await.unwrap().expect("their edit landed");
    check_out(&other, &fetched).await.unwrap();
    let theirs = edit(&other, &root.path().join("again"), "notes", "theirs").await;
    assert!(matches!(theirs, Pushed::Done(_)), "{theirs:?}");
    fetch(&clone).await.unwrap().expect("the shared ref moved");

    rebase_unless_changed(&worktree, &onto, &base, "notes")
        .await
        .unwrap();
    let parent = git(&worktree, &["rev-parse", "HEAD~1"]);
    assert_eq!(parent.trim(), onto.as_str());
    assert_eq!(push(&worktree, &branch).await.unwrap(), Pushed::Rejected);
}
