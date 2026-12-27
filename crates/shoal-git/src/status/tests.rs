use std::{
    fs,
    time::{Duration, SystemTime},
};

use crate::{
    default_branch::DefaultBranch,
    test_support::{commit, git, repository},
};

#[tokio::test]
async fn unretained_work_finds_files_stashes_and_unpushed_commits() {
    let root = tempfile::tempdir().unwrap();
    let upstream = repository(root.path(), "upstream");
    let clone = root.path().join("clone");
    let (upstream_path, clone_path) = (upstream.to_str().unwrap(), clone.to_str().unwrap());
    git(root.path(), &["clone", "-q", upstream_path, clone_path]);
    // What the remote advertises now, not what tracking refs remember.
    let work = async || {
        let mut refs = crate::remote_heads(&clone, "origin").await.unwrap();
        refs.extend(crate::remote_tags(&clone, "origin").await.unwrap());
        let kept = crate::present_heads(&clone, &refs).await.unwrap();
        super::unretained_work(&clone, &kept).await.unwrap()
    };
    assert!(!work().await);
    fs::write(clone.join("tracked"), "changed\n").unwrap();
    assert!(work().await);
    let identity = ["-c", "user.name=T", "-c", "user.email=t@example.invalid"];
    git(&clone, &[&identity[..], &["stash", "-q"]].concat());
    assert!(work().await, "a stash");
    git(&clone, &["stash", "drop", "-q"]);
    assert!(!work().await);
    git(&clone, &["bisect", "start"]);
    assert!(work().await, "a bisect under way");
    git(&clone, &["bisect", "reset"]);
    assert!(!work().await);
    git(&clone, &["switch", "-q", "--detach"]);
    fs::write(clone.join("detached"), "detached\n").unwrap();
    commit(&clone, "detached");
    assert!(work().await, "a commit on a detached HEAD");
    git(&clone, &["tag", "kept"]);
    git(&clone, &["switch", "-q", "main"]);
    assert!(work().await, "a commit only a local tag has");
    git(&clone, &["push", "-q", "origin", "kept"]);
    assert!(!work().await, "a commit a remote tag has");
    git(&clone, &["switch", "-q", "--detach"]);
    fs::write(clone.join("annotated"), "annotated\n").unwrap();
    commit(&clone, "annotated");
    let tag = ["tag", "-a", "-m", "release", "release"];
    git(&clone, &[&identity[..], &tag].concat());
    git(&clone, &["switch", "-q", "main"]);
    assert!(work().await, "a commit only a local annotated tag has");
    git(&clone, &["push", "-q", "origin", "release"]);
    assert!(!work().await, "a commit a remote annotated tag has");
    git(&clone, &["switch", "-q", "-c", "local"]);
    fs::write(clone.join("new"), "new\n").unwrap();
    commit(&clone, "new");
    assert!(work().await, "a local commit");
    git(&clone, &["push", "-q", "origin", "local"]);
    assert!(!work().await, "a pushed commit");
    // A branch the remote deleted leaves a stale tracking ref behind.
    git(&upstream, &["branch", "-q", "-D", "local"]);
    assert!(work().await, "a commit only a stale tracking ref has");
}

#[tokio::test]
async fn a_committed_head_is_read_only_without_uncommitted_changes() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let head = crate::head_and_branch(&repo).await.unwrap().0;
    let committed = async || super::committed_head(&repo).await.unwrap();
    assert_eq!(committed().await, Some(head));
    fs::write(repo.join("untracked"), "new\n").unwrap();
    assert_eq!(committed().await, None, "an untracked file");
    fs::remove_file(repo.join("untracked")).unwrap();
    fs::write(repo.join("tracked"), "changed\n").unwrap();
    assert_eq!(committed().await, None, "a changed file");
    commit(&repo, "tracked");
    let head = crate::head_and_branch(&repo).await.unwrap().0;
    assert_eq!(committed().await, Some(head));
}

#[tokio::test]
async fn status_leaves_a_stale_index_unwritten() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let tracked = fs::File::options()
        .write(true)
        .open(repo.join("tracked"))
        .unwrap();
    tracked
        .set_modified(SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
    let index = fs::read(repo.join(".git/index")).unwrap();

    assert_eq!(super::porcelain(&repo).await.unwrap(), "");
    assert_eq!(super::changed_files(&repo).await.unwrap(), "");
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
}

#[tokio::test]
async fn an_unrelated_history_is_not_merged() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    git(&repo, &["checkout", "-q", "--orphan", "pages"]);
    fs::write(repo.join("index.html"), "site\n").unwrap();
    commit(&repo, "index.html");
    assert!(!super::merged_into(&repo, "pages", "main").await.unwrap());
}

#[tokio::test]
async fn uncommitted_attributes_leave_a_picked_commit_merged() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let change = |first: &str, last: &str| {
        let text = format!("{first}\n{}{last}\n", "unchanged\n".repeat(10));
        fs::write(repo.join("file"), text).unwrap();
        commit(&repo, "file");
    };
    change("first", "last");
    git(&repo, &["checkout", "-q", "-b", "topic"]);
    change("picked", "last");
    git(&repo, &["checkout", "-q", "main"]);
    change("first", "other");
    change("picked", "other");
    change("later", "other");

    fs::write(repo.join(".gitattributes"), "file -diff\n").unwrap();
    assert!(super::merged_into(&repo, "topic", "main").await.unwrap());
}

#[tokio::test]
async fn merged_into_sees_merges_squashes_and_rebases() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    git(&repo, &["checkout", "-q", "-b", "topic"]);
    for file in ["one", "two"] {
        fs::write(repo.join(file), format!("{file}\n")).unwrap();
        commit(&repo, file);
    }
    let merged = async |target: &str| super::merged_into(&repo, "HEAD", target).await.unwrap();
    assert!(!merged("main").await);

    git(&repo, &["checkout", "-q", "-b", "squashed", "main"]);
    git(&repo, &["merge", "-q", "--squash", "topic"]);
    git(&repo, &["commit", "-q", "-m", "squash"]);
    fs::write(repo.join("later"), "later\n").unwrap();
    commit(&repo, "later");
    git(&repo, &["checkout", "-q", "-b", "rebased", "main"]);
    fs::write(repo.join("other"), "other\n").unwrap();
    commit(&repo, "other");
    git(&repo, &["cherry-pick", "main..topic"]);
    git(&repo, &["checkout", "-q", "topic"]);
    assert!(merged("squashed").await);
    assert!(merged("rebased").await);
    assert!(merged("topic").await);

    // A merge whose resolution adds its own change is not proven by the
    // patches of its parents, which a rebase onto the target carries.
    git(&repo, &["checkout", "-q", "-b", "side", "main"]);
    fs::write(repo.join("side"), "side\n").unwrap();
    commit(&repo, "side");
    git(&repo, &["checkout", "-q", "-b", "merging", "topic"]);
    git(&repo, &["merge", "-q", "--no-ff", "--no-commit", "side"]);
    fs::write(repo.join("resolution"), "only in the merge\n").unwrap();
    git(&repo, &["add", "resolution"]);
    git(&repo, &["commit", "-q", "-m", "merge side"]);
    git(&repo, &["checkout", "-q", "-b", "picked", "main"]);
    git(&repo, &["cherry-pick", "main..topic", "side"]);
    git(&repo, &["checkout", "-q", "merging"]);
    assert!(!merged("picked").await);
    git(&repo, &["checkout", "-q", "topic"]);

    fs::write(repo.join("three"), "three\n").unwrap();
    commit(&repo, "three");
    for target in ["squashed", "rebased", "main"] {
        assert!(!merged(target).await, "{target}");
    }
}

#[tokio::test]
async fn a_ref_records_the_tree_head_state_reads() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    fs::write(repo.join("one"), "one\n").unwrap();
    commit(&repo, "one");
    let copy = git(&repo, &["commit-tree", "HEAD^{tree}", "-m", "copy"]);
    git(&repo, &["update-ref", "refs/heads/copy", copy.trim()]);
    let tree = crate::head_state(&repo).await.unwrap().tree;
    assert!(super::records_tree(&repo, "copy", &tree).await);
    assert!(!super::records_tree(&repo, "main~1", &tree).await);
}

#[tokio::test]
async fn default_refs_list_the_existing_local_upstream_and_remote_branch() {
    let root = tempfile::tempdir().unwrap();
    let upstream = repository(root.path(), "upstream");
    let clone = root.path().join("clone");
    let (upstream_path, clone_path) = (upstream.to_str().unwrap(), clone.to_str().unwrap());
    git(root.path(), &["clone", "-q", upstream_path, clone_path]);
    let origin = |name: &str| DefaultBranch {
        remote: Some("origin".into()),
        name: name.into(),
    };
    let refs = async |name: &str| super::default_refs(&clone, &origin(name)).await.unwrap();
    assert_eq!(
        refs("main").await,
        ["refs/heads/main", "refs/remotes/origin/main"]
    );
    git(&clone, &["remote", "add", "fork", upstream_path]);
    git(&clone, &["fetch", "-q", "fork"]);
    git(
        &clone,
        &["branch", "-q", "--set-upstream-to=fork/main", "main"],
    );
    assert_eq!(
        refs("main").await,
        [
            "refs/heads/main",
            "refs/remotes/fork/main",
            "refs/remotes/origin/main"
        ]
    );
    git(&clone, &["branch", "-q", "--unset-upstream", "main"]);
    git(
        &clone,
        &["update-ref", "refs/remotes/origin/trunk/old", "HEAD"],
    );
    assert_eq!(refs("trunk").await, Vec::<String>::new());
    git(&clone, &["branch", "-q", "trunk"]);
    assert_eq!(refs("trunk").await, ["refs/heads/trunk"]);
    let refs_dir = clone.join(".git/refs");
    fs::write(refs_dir.join("remotes/origin/main"), "broken\n").unwrap();
    super::default_refs(&clone, &origin("main"))
        .await
        .unwrap_err();
    fs::write(refs_dir.join("heads/trunk"), "broken\n").unwrap();
    super::default_refs(&clone, &origin("trunk"))
        .await
        .unwrap_err();
}

#[tokio::test]
async fn a_status_read_finds_the_conflicts_of_the_index() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    git(&repo, &["checkout", "-q", "-b", "other"]);
    fs::write(repo.join("tracked"), "other\n").unwrap();
    commit(&repo, "tracked");
    git(&repo, &["checkout", "-q", "main"]);
    fs::write(repo.join("tracked"), "main\n").unwrap();
    commit(&repo, "tracked");
    let status = super::porcelain(&repo).await.unwrap();
    assert!(!super::lists_unmerged(&status), "{status}");
    let program = crate::test_support::developer_tools()
        .map_or_else(|| "git".into(), |tools| tools.join("git"));
    let merge = crate::test_support::isolate(&mut std::process::Command::new(program), &repo)
        .args(["merge", "-q", "other"])
        .output()
        .unwrap();
    assert!(!merge.status.success(), "the merge conflicts");
    // Without its marker, only the index tells the merge is under way.
    fs::remove_file(repo.join(".git/MERGE_HEAD")).unwrap();
    let status = super::porcelain(&repo).await.unwrap();
    assert!(super::lists_unmerged(&status), "{status}");
    assert!(super::operation_in_progress(&repo).await.unwrap());
}
