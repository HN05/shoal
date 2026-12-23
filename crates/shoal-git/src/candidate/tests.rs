use std::{
    fs,
    path::{Path, PathBuf},
};

use shoal_refs::CommitId;

use super::*;
use crate::test_support::{commit_as, git, isolate, repository, repository_with};

const SHARED: &str = "a\nb\nc\nd\ne\nf\n";

/// `main` with a commit past the PRs' fork point, and branches `one` (two
/// commits), `two` and `three`, which change the same line of `tracked`, and
/// `four`, which changes another line of a file `main` changed. Each PR commit
/// has its own author, committer and dates.
fn origin(root: &Path) -> PathBuf {
    let repo = repository_with(
        root,
        "origin",
        &[("tracked", "initial\n"), ("shared", SHARED)],
    );
    let fork = rev(&repo, "main");
    let last_line_changed = SHARED.replace('f', "F");
    let prs: [(&str, &[(&str, &str)]); 4] = [
        ("one", &[("one", "1\n"), ("one", "1\n1\n")]),
        ("two", &[("tracked", "two\n")]),
        ("three", &[("tracked", "three\n")]),
        ("four", &[("shared", &last_line_changed)]),
    ];
    for (branch, commits) in prs {
        git(&repo, &["switch", "-q", "-c", branch, fork.as_str()]);
        for (index, (file, text)) in commits.iter().enumerate() {
            fs::write(repo.join(file), text).unwrap();
            git(&repo, &["add", file]);
            commit_by(&repo, branch, &format!("{branch} {index}\n\nWhy {branch}."));
        }
    }
    git(&repo, &["switch", "-q", "main"]);
    fs::write(repo.join("shared"), SHARED.replace('a', "A")).unwrap();
    commit_as(&repo, "shared", "main");
    repo
}

fn commit_by(repo: &Path, name: &str, message: &str) {
    let status = isolate(&mut std::process::Command::new("git"), repo)
        .args(["-c", "commit.gpgSign=false", "commit", "-q", "-m", message])
        .env("GIT_AUTHOR_NAME", format!("Author {name}"))
        .env("GIT_AUTHOR_EMAIL", format!("{name}@author.example"))
        .env("GIT_AUTHOR_DATE", "2001-02-03T04:05:06+0100")
        .env("GIT_COMMITTER_NAME", format!("Committer {name}"))
        .env("GIT_COMMITTER_EMAIL", format!("{name}@committer.example"))
        .env("GIT_COMMITTER_DATE", "2002-03-04T05:06:07-0500")
        .status()
        .unwrap();
    assert!(status.success());
}

/// A clone whose own identity differs from every other clone's.
fn clone(root: &Path, origin: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    let (origin, target) = (origin.to_str().unwrap(), path.to_str().unwrap());
    git(root, &["clone", "-q", "--no-local", origin, target]);
    git(&path, &["config", "user.name", name]);
    git(
        &path,
        &["config", "user.email", &format!("{name}@example.com")],
    );
    path
}

fn rev(repo: &Path, revision: &str) -> CommitId {
    git(repo, &["rev-parse", revision]).trim().into()
}

fn heads(repo: &Path) -> Vec<CommitId> {
    let branches = ["one", "two", "three", "four"];
    branches
        .iter()
        .map(|branch| rev(repo, &format!("origin/{branch}")))
        .collect()
}

fn metadata(repo: &Path, commit: &CommitId) -> String {
    let format = "--format=%an <%ae> %ad%n%cn <%ce> %cd%n%B";
    git(repo, &["show", "-s", "--date=raw", format, commit.as_str()])
}

fn last(outcome: &PrOutcome) -> &CommitId {
    match outcome {
        PrOutcome::Replayed { last, .. } => last,
        PrOutcome::Conflicted { head, .. } => panic!("the PR at {head} conflicted"),
        PrOutcome::Unreplayable { head, cause } => panic!("the PR at {head} is {cause:?}"),
    }
}

fn subjects(repo: &Path, base: &CommitId, tip: &CommitId) -> String {
    let range = format!("{base}..{tip}");
    git(repo, &["log", "--reverse", "--format=%s", &range])
}

const BINARY: &str = "* merge=binary\n";

struct Built {
    _root: tempfile::TempDir,
    repo: PathBuf,
    candidate: Candidate,
}

/// Builds the candidate in a plain clone and in clones whose repository
/// attributes or config would turn every merge into a binary one.
async fn built_in_every_clone(batch: impl Fn(&Path) -> Batch) -> Built {
    let root = tempfile::tempdir().unwrap();
    let origin = origin(root.path());
    let first = clone(root.path(), &origin, "first");
    let attributed = clone(root.path(), &origin, "attributed");
    fs::write(attributed.join(".git/info/attributes"), BINARY).unwrap();
    let configured = clone(root.path(), &origin, "configured");
    let attributes = root.path().join("attributes");
    fs::write(&attributes, BINARY).unwrap();
    let attributes = attributes.to_str().unwrap();
    git(&configured, &["config", "core.attributesFile", attributes]);
    let base = rev(&first, "origin/main");
    let built = build(&first, &base, &batch(&first)).await.unwrap();
    for other in [attributed, configured] {
        let again = build(&other, &base, &batch(&other)).await.unwrap();
        assert_eq!(built, again, "built in {}", other.display());
    }
    Built {
        _root: root,
        repo: first,
        candidate: built,
    }
}

#[tokio::test]
async fn a_rebase_candidate_has_the_same_ids_in_every_clone() {
    let Built {
        _root,
        repo,
        candidate,
    } = built_in_every_clone(|repo| Batch::Rebase(heads(repo))).await;
    let base = rev(&repo, "origin/main");
    assert_eq!(
        subjects(&repo, &base, &candidate.tip),
        "one 0\none 1\ntwo 0\nfour 0\n"
    );
    let [one, _, three, four] = &candidate.prs[..] else {
        panic!("{candidate:?}");
    };
    let heads = heads(&repo);
    assert_eq!(metadata(&repo, last(one)), metadata(&repo, &heads[0]));
    assert_eq!(last(four), &candidate.tip);
    let PrOutcome::Conflicted { head, paths } = three else {
        panic!("{three:?}");
    };
    assert_eq!((head, &paths[..]), (&heads[2], &["tracked".to_owned()][..]));
}

#[tokio::test]
async fn a_squash_candidate_has_the_same_ids_in_every_clone() {
    let squashed = |repo: &Path| {
        let prs = heads(repo).into_iter().enumerate();
        Batch::Squash(
            prs.map(|(index, head)| SquashedPr {
                head,
                message: format!("PR {index}\n\n\n"),
            })
            .collect(),
        )
    };
    let Built {
        _root,
        repo,
        candidate,
    } = built_in_every_clone(squashed).await;
    let base = rev(&repo, "origin/main");
    assert_eq!(subjects(&repo, &base, &candidate.tip), "PR 0\nPR 1\nPR 3\n");
    assert!(matches!(candidate.prs[2], PrOutcome::Conflicted { .. }));
    let one = last(&candidate.prs[0]);
    let head = metadata(&repo, &heads(&repo)[0]);
    let identity_and_dates = |text: &str| text.lines().take(2).collect::<Vec<_>>().join("\n");
    let squashed = metadata(&repo, one);
    assert_eq!(identity_and_dates(&squashed), identity_and_dates(&head));
    assert!(squashed.ends_with("\nPR 0\n\n"), "{squashed}");
    let tree = |commit: &CommitId| git(&repo, &["rev-parse", &format!("{commit}:one")]);
    assert_eq!(tree(one), tree(&heads(&repo)[0]));
}

#[tokio::test]
async fn a_pr_on_the_base_replays_as_its_own_commits() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let base = rev(&repo, "main");
    git(&repo, &["switch", "-q", "-c", "topic"]);
    fs::write(repo.join("topic"), "topic\n").unwrap();
    git(&repo, &["add", "topic"]);
    commit_by(&repo, "topic", "Topic");
    let head = rev(&repo, "topic");

    let candidate = build(&repo, &base, &Batch::Rebase(vec![head.clone()]))
        .await
        .unwrap();
    assert_eq!(candidate.tip, head);
}

#[tokio::test]
async fn a_pr_whose_changes_the_candidate_has_adds_no_commit() {
    let root = tempfile::tempdir().unwrap();
    let origin = origin(root.path());
    let base = rev(&origin, "main");
    let four = rev(&origin, "four");
    let candidate = build(
        &origin,
        &base,
        &Batch::Rebase(vec![four.clone(), four.clone()]),
    )
    .await
    .unwrap();
    let [first, second] = &candidate.prs[..] else {
        panic!("{candidate:?}");
    };
    assert_eq!(last(first), last(second));
}

#[tokio::test]
async fn a_rebase_keeps_empty_commits_and_leaves_out_those_the_base_took() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    git(&repo, &["switch", "-q", "-c", "topic"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "Empty"]);
    for file in ["picked", "kept"] {
        fs::write(repo.join(file), "text\n").unwrap();
        git(&repo, &["add", file]);
        git(&repo, &["commit", "-q", "-m", file]);
    }
    git(&repo, &["switch", "-q", "main"]);
    git(&repo, &["cherry-pick", "topic~1"]);
    let base = rev(&repo, "main");

    let topic = rev(&repo, "topic");
    let candidate = build(&repo, &base, &Batch::Rebase(vec![topic]))
        .await
        .unwrap();
    assert_eq!(subjects(&repo, &base, &candidate.tip), "Empty\nkept\n");
}

/// `main`, the orphan branch `vendored`, `subtree`, which merges it into
/// `main`, and `topic`, which adds a file on `main`.
struct Unrelated {
    _root: tempfile::TempDir,
    repo: PathBuf,
    base: CommitId,
    vendored: CommitId,
    subtree: CommitId,
    topic: CommitId,
}

fn unrelated() -> Unrelated {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let base = rev(&repo, "main");
    git(&repo, &["switch", "-q", "--orphan", "vendored"]);
    fs::write(repo.join("vendored"), "vendored\n").unwrap();
    git(&repo, &["add", "vendored"]);
    git(&repo, &["commit", "-q", "-m", "Vendored"]);
    git(&repo, &["switch", "-q", "-c", "subtree", "main"]);
    let merge = ["merge", "-q", "--allow-unrelated-histories"];
    git(
        &repo,
        &[&merge[..], &["-m", "Add vendored", "vendored"]].concat(),
    );
    git(&repo, &["switch", "-q", "-c", "topic", "main"]);
    fs::write(repo.join("topic"), "topic\n").unwrap();
    git(&repo, &["add", "topic"]);
    git(&repo, &["commit", "-q", "-m", "Topic"]);
    Unrelated {
        vendored: rev(&repo, "vendored"),
        subtree: rev(&repo, "subtree"),
        topic: rev(&repo, "topic"),
        _root: root,
        repo,
        base,
    }
}

/// The last commit of `candidate`'s second PR, once `cause` left out the
/// first, at `head`.
fn left_out_first(candidate: &Candidate, head: &CommitId, cause: Unreplayable) -> CommitId {
    let [first, second] = &candidate.prs[..] else {
        panic!("{candidate:?}");
    };
    let expected = PrOutcome::Unreplayable {
        head: head.clone(),
        cause,
    };
    assert_eq!(first, &expected);
    last(second).clone()
}

#[tokio::test]
async fn a_rebase_leaves_out_a_pr_with_a_parentless_commit() {
    let prs = unrelated();
    let batch = Batch::Rebase(vec![prs.subtree.clone(), prs.topic.clone()]);
    let candidate = build(&prs.repo, &prs.base, &batch).await.unwrap();
    let cause = Unreplayable::Parentless(prs.vendored.clone());
    assert_eq!(left_out_first(&candidate, &prs.subtree, cause), prs.topic);
}

#[tokio::test]
async fn a_squash_leaves_out_a_pr_that_shares_no_history() {
    let prs = unrelated();
    let squashed = |head: &CommitId| SquashedPr {
        head: head.clone(),
        message: "PR".to_owned(),
    };
    let batch = Batch::Squash(vec![squashed(&prs.vendored), squashed(&prs.topic)]);
    let candidate = build(&prs.repo, &prs.base, &batch).await.unwrap();
    let last = left_out_first(&candidate, &prs.vendored, Unreplayable::Unrelated);
    assert_eq!(subjects(&prs.repo, &prs.base, &last), "PR\n");
}
