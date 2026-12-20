use std::ffi::OsString;
use std::path::PathBuf;

use shoal_core::test_support::{git, repository};
use shoal_refs::CommitId;

use super::*;

/// A workspace whose `origin` is a bare remote whose `topic` has the
/// workspace's first commit, and a forced push of a second commit over it.
struct Fixture {
    _root: tempfile::TempDir,
    repo: PathBuf,
    remote: PathBuf,
    push: PushSpecification,
}

fn fixture() -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "work");
    let remote = root.path().join("remote.git");
    let bare = remote.to_str().unwrap();
    git(root.path(), &["init", "--quiet", "--bare", bare]);
    git(&repo, &["remote", "add", "origin", bare]);
    git(
        &repo,
        &["push", "--quiet", "origin", "HEAD:refs/heads/topic"],
    );
    let replaces = git(&repo, &["rev-parse", "HEAD"]).trim().to_owned();
    git(
        &repo,
        &[
            "commit",
            "--quiet",
            "--amend",
            "--allow-empty",
            "-m",
            "amended",
        ],
    );
    let commit = CommitId::from(git(&repo, &["rev-parse", "HEAD"]).trim());
    let push = PushSpecification {
        remote: "origin".to_owned(),
        url: None,
        destination: "refs/heads/topic".to_owned(),
        commit: Some(commit),
        replaces: Some(replaces),
        source: None,
        agent: None,
    };
    Fixture {
        _root: root,
        repo,
        remote,
        push,
    }
}

/// The exit code of `command`, the approved push, run in `repo`.
fn run(repo: &Path, command: Vec<OsString>) -> i32 {
    let (program, args) = command.split_first().unwrap();
    let status = std::process::Command::new(program)
        .args(args)
        .current_dir(repo)
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    status.code().unwrap()
}

fn remote_topic(fixture: &Fixture) -> String {
    let topic = git(&fixture.remote, &["rev-parse", "refs/heads/topic"]);
    topic.trim().to_owned()
}

#[tokio::test]
async fn a_push_the_remote_has_is_not_published_again() {
    let fixture = fixture();
    let (repo, push) = (&fixture.repo, &fixture.push);
    assert_eq!(run(repo, git::approved_push_command(push)), 0);
    let publish = || async { panic!("the remote has the push already") };
    assert_eq!(land(repo, push, publish).await.unwrap(), Landing::Found);
}

#[tokio::test]
async fn a_repeated_forced_push_that_a_lost_worker_landed_counts_as_pushed() {
    let fixture = fixture();
    let (repo, push) = (&fixture.repo, &fixture.push);
    // The lost worker's push lands after this worker read the remote, so
    // this worker's lease names a commit the remote no longer has.
    let publish = || async {
        assert_eq!(run(repo, git::approved_push_command(push)), 0);
        Ok(run(repo, git::approved_push_command(push)))
    };
    assert_eq!(land(repo, push, publish).await.unwrap(), Landing::Pushed);
    let commit = push.commit.as_ref().unwrap();
    assert_eq!(remote_topic(&fixture), commit.as_str());
}

#[tokio::test]
async fn a_refused_push_the_remote_lacks_fails_with_its_exit_code() {
    let fixture = fixture();
    let (repo, push) = (&fixture.repo, &fixture.push);
    git(
        repo,
        &["commit", "--quiet", "--allow-empty", "-m", "elsewhere"],
    );
    git(
        repo,
        &[
            "push",
            "--quiet",
            "--force",
            "origin",
            "HEAD:refs/heads/topic",
        ],
    );
    let moved = remote_topic(&fixture);
    let publish = || async { Ok(run(repo, git::approved_push_command(push))) };
    let landing = land(repo, push, publish).await.unwrap();
    assert!(
        matches!(landing, Landing::Failed(code) if code != 0),
        "{landing:?}"
    );
    assert_eq!(remote_topic(&fixture), moved);
}
