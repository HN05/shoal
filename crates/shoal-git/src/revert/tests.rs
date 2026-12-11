use super::*;
use crate::test_support::{git, isolated_test, printed, repository};
use shoal_refs::CommitId;
use std::fs;

/// The production Git calls use the caller's configuration and hooks, so the
/// cases run in a process without the user's.
#[tokio::test]
async fn reverts_run_without_the_users_git_configuration() {
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(300),
        isolated_test(root.path(), "revert::tests::revert_cases").output(),
    )
    .await
    .expect("the revert cases stalled")
    .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("1 passed"), "{stdout}");
}

#[tokio::test]
#[ignore = "isolated environment launched by reverts_run_without_the_users_git_configuration"]
async fn revert_cases() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    merge_commits_revert_against_their_first_parent().await;
    rebased_commits_revert_together_and_a_squash_alone().await;
    a_matching_message_does_not_make_a_base_commit_part_of_the_pr().await;
    merges_of_a_squashed_head_revert_and_imported_merges_refuse().await;
    a_partial_copy_of_the_pr_is_refused().await;
    missing_pr_commits_are_fetched_from_the_head_ref().await;
    conflicting_reverts_report_their_paths_and_abort_cleanly().await;
    changes_to_tracked_files_refuse_the_revert().await;
    a_revert_cut_off_before_its_commit_starts_over().await;
    a_committed_revert_is_not_made_again().await;
    a_message_git_cleans_still_names_its_commit().await;
    a_signed_revert_commit_is_found_whatever_the_log_shows().await;
    a_worktree_off_its_start_commit_refuses_the_revert().await;
    the_commit_takes_the_profile_and_skips_hooks().await;
    the_commit_takes_the_configured_environment().await;
    a_failed_commit_says_what_git_printed().await;
}

fn with_topic() -> (tempfile::TempDir, std::path::PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    git(&repo, &["switch", "-c", "topic"]);
    for file in ["a", "b"] {
        add(&repo, file, &format!("Add {file}"));
    }
    git(&repo, &["switch", "main"]);
    add(&repo, "base", "Add base");
    (root, repo)
}

fn add(repo: &Path, file: &str, message: &str) {
    fs::write(repo.join(file), format!("{file}\n")).unwrap();
    git(repo, &["add", file]);
    git(repo, &["commit", "-m", message]);
}

fn topic_commits(repo: &Path) -> Vec<CommitId> {
    git(repo, &["rev-list", "--reverse", "main..topic"])
        .lines()
        .map(CommitId::from)
        .collect()
}

fn head(repo: &Path) -> CommitId {
    rev(repo, "HEAD")
}

fn rev(repo: &Path, rev: &str) -> CommitId {
    git(repo, &["rev-parse", rev]).trim().into()
}

fn merged<'a>(merge_commit: &'a CommitId, commits: &'a [CommitId]) -> Merged<'a> {
    Merged {
        merge_commit,
        head: commits.last().expect("a PR has commits"),
        commits,
        head_ref: None,
    }
}

/// Revert `merge` on the worktree's current HEAD.
async fn reverted(repo: &Path, merge: &Merge, message: &str) -> Result<Reverted> {
    reverted_from(repo, merge, message, &head(repo)).await
}

/// Revert `merge` from HEAD with `publishing`.
async fn published(repo: &Path, merge: &Merge, publishing: &Publishing) -> Result<Reverted> {
    let start = head(repo);
    let reverting = Reverting {
        merge,
        message: "Revert",
        start: &start,
    };
    revert(repo, &reverting, publishing).await
}

async fn reverted_from(
    repo: &Path,
    merge: &Merge,
    message: &str,
    start: &CommitId,
) -> Result<Reverted> {
    let reverting = Reverting {
        merge,
        message,
        start,
    };
    revert(repo, &reverting, &Publishing::default()).await
}

/// A worktree whose main branch merged the topic with a merge commit, and
/// the merge.
async fn merged_topic() -> (tempfile::TempDir, std::path::PathBuf, Merge) {
    let (root, repo) = with_topic();
    let commits = topic_commits(&repo);
    git(&repo, &["merge", "--no-ff", "-m", "Merge topic", "topic"]);
    let merge = Merge::of(&repo, &merged(&head(&repo), &commits))
        .await
        .unwrap();
    (root, repo, merge)
}

async fn merge_commits_revert_against_their_first_parent() {
    let (_root, repo) = with_topic();
    let commits = topic_commits(&repo);
    git(&repo, &["merge", "--no-ff", "-m", "Merge topic", "topic"]);
    let merge = Merge::of(&repo, &merged(&head(&repo), &commits))
        .await
        .unwrap();
    assert_eq!(merge, Merge::Commit(head(&repo)));
    let outcome = reverted(&repo, &merge, "Revert \"Topic\"").await.unwrap();
    assert_eq!(outcome, Reverted::Committed);
    assert!(!repo.join("a").exists() && !repo.join("b").exists());
    assert!(repo.join("base").exists());
    assert_eq!(
        git(&repo, &["log", "-1", "--format=%s"]),
        "Revert \"Topic\"\n"
    );
    assert!(reverted(&repo, &merge, "Again").await.is_err());
}

async fn rebased_commits_revert_together_and_a_squash_alone() {
    let (_root, repo) = with_topic();
    let commits = topic_commits(&repo);
    let before = head(&repo);
    git(&repo, &["cherry-pick", "main..topic"]);
    let rebased = head(&repo);
    let merge = Merge::of(&repo, &merged(&rebased, &commits)).await.unwrap();
    let first = rev(&repo, "HEAD~1");
    assert_eq!(merge, Merge::Commits(vec![rebased, first]));
    assert_eq!(
        reverted(&repo, &merge, "Revert").await.unwrap(),
        Reverted::Committed
    );
    assert!(!repo.join("a").exists() && !repo.join("b").exists());

    git(&repo, &["reset", "--hard", before.as_str()]);
    git(&repo, &["merge", "--squash", "topic"]);
    git(&repo, &["commit", "-m", "Topic (#7)"]);
    let squashed = head(&repo);
    let merge = Merge::of(&repo, &merged(&squashed, &commits))
        .await
        .unwrap();
    assert_eq!(merge, Merge::Commits(vec![squashed]));
}

async fn a_matching_message_does_not_make_a_base_commit_part_of_the_pr() {
    let (_root, repo) = with_topic();
    let commits = topic_commits(&repo);
    add(&repo, "unrelated", "Add a");
    git(&repo, &["merge", "--squash", "topic"]);
    git(&repo, &["commit", "-m", "Add b"]);
    let squashed = head(&repo);
    let merge = Merge::of(&repo, &merged(&squashed, &commits))
        .await
        .unwrap();
    assert_eq!(merge, Merge::Commits(vec![squashed]));
}

async fn merges_of_a_squashed_head_revert_and_imported_merges_refuse() {
    let (_root, repo) = with_topic();
    let commits = topic_commits(&repo);
    // GitLab squashes the source branch, then merges the squash.
    git(&repo, &["switch", "-c", "squashed", "main~1"]);
    git(&repo, &["merge", "--squash", "topic"]);
    git(&repo, &["commit", "-m", "Topic"]);
    git(&repo, &["switch", "main"]);
    git(
        &repo,
        &["merge", "--no-ff", "-m", "Merge topic", "squashed"],
    );
    let merge = Merge::of(&repo, &merged(&head(&repo), &commits))
        .await
        .unwrap();
    assert_eq!(merge, Merge::Commit(head(&repo)));

    // A source branch that merged main, then fast-forwarded main: its tip
    // merges main's commits, not the PR's.
    git(&repo, &["reset", "--hard", "HEAD~1"]);
    git(&repo, &["switch", "topic"]);
    git(&repo, &["merge", "--no-ff", "-m", "Merge main", "main"]);
    let tip = head(&repo);
    git(&repo, &["switch", "main"]);
    git(&repo, &["merge", "--ff-only", "topic"]);
    let facts = Merged {
        head: &tip,
        ..merged(&tip, &commits)
    };
    assert!(Merge::of(&repo, &facts).await.is_err());
}

async fn a_partial_copy_of_the_pr_is_refused() {
    let (_root, repo) = with_topic();
    let commits = topic_commits(&repo);
    git(&repo, &["cherry-pick", "topic"]);
    assert!(
        Merge::of(&repo, &merged(&head(&repo), &commits))
            .await
            .is_err()
    );
}

async fn missing_pr_commits_are_fetched_from_the_head_ref() {
    let (root, origin) = with_topic();
    let commits = topic_commits(&origin);
    git(&origin, &["cherry-pick", "main..topic"]);
    git(&origin, &["update-ref", "refs/pull/7/head", "topic"]);
    git(&origin, &["branch", "-D", "topic"]);
    let local = root.path().join("local");
    git(
        root.path(),
        &[
            "clone",
            "--quiet",
            "--no-local",
            origin.to_str().unwrap(),
            "local",
        ],
    );
    let rebased = head(&local);
    assert!(
        !crate::has_commit(&local, commits[0].as_str())
            .await
            .unwrap()
    );
    assert!(
        Merge::of(&local, &merged(&rebased, &commits))
            .await
            .is_err()
    );

    // A hook that refuses every ref update, which the fetch never runs.
    let hook = local.join(".git/hooks/reference-transaction");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let facts = Merged {
        head_ref: Some("refs/pull/7/head"),
        ..merged(&rebased, &commits)
    };
    let merge = Merge::of(&local, &facts).await.unwrap();
    let first = rev(&local, "HEAD~1");
    assert_eq!(merge, Merge::Commits(vec![rebased, first]));
    assert_eq!(git(&local, &["for-each-ref", "refs/shoal"]), "");
}

async fn conflicting_reverts_report_their_paths_and_abort_cleanly() {
    let (_root, repo) = with_topic();
    let commits = topic_commits(&repo);
    git(&repo, &["merge", "--no-ff", "-m", "Merge topic", "topic"]);
    let merge = Merge::of(&repo, &merged(&head(&repo), &commits))
        .await
        .unwrap();
    fs::write(repo.join("a"), "changed since\n").unwrap();
    git(&repo, &["commit", "-am", "Change a"]);
    let before = head(&repo);
    let outcome = reverted(&repo, &merge, "Revert").await.unwrap();
    assert_eq!(outcome, Reverted::Conflicts(vec!["a".into()]));
    assert_eq!(head(&repo), before);
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
}

async fn changes_to_tracked_files_refuse_the_revert() {
    let (_root, repo) = with_topic();
    let commits = topic_commits(&repo);
    git(&repo, &["merge", "--no-ff", "-m", "Merge topic", "topic"]);
    let merge = Merge::of(&repo, &merged(&head(&repo), &commits))
        .await
        .unwrap();
    fs::write(repo.join("tracked"), "set up\n").unwrap();
    git(&repo, &["add", "tracked"]);
    assert!(reverted(&repo, &merge, "Revert").await.is_err());
    assert_eq!(git(&repo, &["log", "-1", "--format=%s"]), "Merge topic\n");
}

async fn a_revert_cut_off_before_its_commit_starts_over() {
    let (_root, repo, merge) = merged_topic().await;
    let start = head(&repo);
    git(&repo, &["revert", "--no-commit", "-m", "1", start.as_str()]);
    let outcome = reverted_from(&repo, &merge, "Revert", &start)
        .await
        .unwrap();
    assert_eq!(outcome, Reverted::Committed);
    assert_eq!(rev(&repo, "HEAD^"), start);
    assert!(!repo.join("a").exists());
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
}

async fn a_committed_revert_is_not_made_again() {
    let (_root, repo, merge) = merged_topic().await;
    let start = head(&repo);
    reverted_from(&repo, &merge, "Revert", &start)
        .await
        .unwrap();
    let made = head(&repo);
    assert!(committed(&repo, "Revert", &start).await.unwrap());
    assert!(!committed(&repo, "Revert", &made).await.unwrap());
    let again = reverted_from(&repo, &merge, "Revert", &start)
        .await
        .unwrap();
    assert_eq!(again, Reverted::Committed);
    assert_eq!(head(&repo), made);
}

async fn a_message_git_cleans_still_names_its_commit() {
    let (_root, repo, merge) = merged_topic().await;
    let start = head(&repo);
    git(&repo, &["config", "commit.cleanup", "strip"]);
    let message = "# Revert fix \n\n\nThis reverts it.  \n";
    reverted_from(&repo, &merge, message, &start).await.unwrap();
    assert!(committed(&repo, message, &start).await.unwrap());
}

/// HEAD rewritten into a commit with a signature header, as a signing
/// profile leaves it.
fn signed_head(repo: &Path) {
    let object = git(repo, &["cat-file", "commit", "HEAD"]);
    let (headers, message) = object.split_once("\n\n").unwrap();
    let signed = format!(
        "{headers}\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n iQ==\n -----END PGP SIGNATURE-----\n\n{message}"
    );
    let path = repo.join(".git/signed-commit");
    fs::write(&path, signed).unwrap();
    let path = path.to_str().unwrap();
    let id = git(repo, &["hash-object", "-t", "commit", "-w", path]);
    git(repo, &["reset", "--soft", id.trim()]);
}

async fn a_signed_revert_commit_is_found_whatever_the_log_shows() {
    let (_root, repo, merge) = merged_topic().await;
    let start = head(&repo);
    reverted_from(&repo, &merge, "Revert", &start)
        .await
        .unwrap();
    signed_head(&repo);
    git(&repo, &["config", "log.showSignature", "true"]);
    assert!(committed(&repo, "Revert", &start).await.unwrap());
}

#[test]
fn a_commit_object_gives_its_parents_and_message_past_a_signature() {
    let object = "tree 1\nparent 2\nparent 3\nauthor A <a> 0 +0000\n\
        gpgsig -----BEGIN PGP SIGNATURE-----\n \n iQ==\n -----END PGP SIGNATURE-----\n\n\
        Revert fix\n\nThis reverts it.\n";
    let (parents, message) = commit_parts(object);
    assert_eq!(parents, [CommitId::from("2"), CommitId::from("3")]);
    assert_eq!(message, "Revert fix\n\nThis reverts it.\n");
}

async fn a_worktree_off_its_start_commit_refuses_the_revert() {
    let (_root, repo, merge) = merged_topic().await;
    let start = head(&repo);
    add(&repo, "other", "Add other");
    let error = reverted_from(&repo, &merge, "Revert", &start)
        .await
        .unwrap_err();
    assert!(format!("{error:#}").contains("moved from"), "{error:#}");
    assert!(repo.join("a").exists());
}

async fn the_commit_takes_the_profile_and_skips_hooks() {
    let (_root, repo) = with_topic();
    let commits = topic_commits(&repo);
    git(&repo, &["merge", "--no-ff", "-m", "Merge topic", "topic"]);
    let merge = Merge::of(&repo, &merged(&head(&repo), &commits))
        .await
        .unwrap();
    // A hook that refuses every commit, which the revert never runs, even
    // where the profile names its directory.
    let hooks = repo.join(".git/profile-hooks");
    fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("pre-commit");
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let publishing = Publishing {
        profile: vec![
            ("core.hooksPath".to_owned(), hooks.display().to_string()),
            ("user.name".to_owned(), "Profile".to_owned()),
            ("user.email".to_owned(), "profile@example.com".to_owned()),
        ],
        ..Publishing::default()
    };
    let outcome = published(&repo, &merge, &publishing).await.unwrap();
    assert_eq!(outcome, Reverted::Committed);
    assert_eq!(
        git(&repo, &["log", "-1", "--format=%an <%ae>"]),
        "Profile <profile@example.com>\n"
    );
}

async fn the_commit_takes_the_configured_environment() {
    let (_root, repo) = with_topic();
    let commits = topic_commits(&repo);
    git(&repo, &["merge", "--no-ff", "-m", "Merge topic", "topic"]);
    let merge = Merge::of(&repo, &merged(&head(&repo), &commits))
        .await
        .unwrap();
    let identity = [
        ("GIT_AUTHOR_NAME", "Env"),
        ("GIT_AUTHOR_EMAIL", "env@example.com"),
        ("GIT_COMMITTER_NAME", "Env"),
        ("GIT_COMMITTER_EMAIL", "env@example.com"),
    ];
    let publishing = Publishing {
        environment: (identity.into_iter())
            .map(|(name, value)| (name.to_owned(), OsString::from(value)))
            .collect(),
        ..Publishing::default()
    };
    let outcome = published(&repo, &merge, &publishing).await.unwrap();
    assert_eq!(outcome, Reverted::Committed);
    assert_eq!(
        git(&repo, &["log", "-1", "--format=%an <%ae> %cn <%ce>"]),
        "Env <env@example.com> Env <env@example.com>\n"
    );
}

async fn a_failed_commit_says_what_git_printed() {
    let (_root, repo) = with_topic();
    let commits = topic_commits(&repo);
    git(&repo, &["merge", "--no-ff", "-m", "Merge topic", "topic"]);
    let merge = Merge::of(&repo, &merged(&head(&repo), &commits))
        .await
        .unwrap();
    let publishing = Publishing {
        profile: vec![
            ("commit.gpgSign".to_owned(), "true".to_owned()),
            ("gpg.program".to_owned(), "/nonexistent/gpg".to_owned()),
        ],
        ..Publishing::default()
    };
    let error = published(&repo, &merge, &publishing).await.unwrap_err();
    assert!(
        error.to_string().contains("git commit failed: ")
            && error.to_string().contains("/nonexistent/gpg"),
        "{error}"
    );
}

#[test]
fn patch_ids_sort_whatever_order_git_lists_them_in() {
    let output = "fff 111\naaa 222\n";
    assert_eq!(sorted_patch_ids(output), ["aaa", "fff"]);
    assert!(sorted_patch_ids("").is_empty());
}
