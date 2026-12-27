use std::os::unix::net::{UnixListener, UnixStream};

use super::*;
use crate::test_support::{git, git_with_identity};

async fn moved_after_its_check(format: &str) {
    let root = tempfile::tempdir().unwrap();
    let (work, remote) = (root.path().join("work"), root.path().join("remote.git"));
    let (work_path, path) = (work.to_str().unwrap(), remote.to_str().unwrap());
    let url = &format!("file://{path}");
    let object_format = format!("--object-format={format}");
    git(root.path(), &["init", "--quiet", &object_format, work_path]);
    git(
        root.path(),
        &["init", "--quiet", "--bare", &object_format, path],
    );
    let push = |file: &str| {
        std::fs::write(work.join(file), "text\n").unwrap();
        git(&work, &["add", file]);
        git_with_identity(&work, &["commit", "--quiet", "-m", file]);
        git(&work, &["push", "--quiet", url, "HEAD:refs/heads/topic"]);
        CommitId::from(git(&work, &["rev-parse", "HEAD"]).trim())
    };
    let checked = push("first");
    let pushed = push("later");
    let login = GitLogin {
        username: "token",
        password: "secret".into(),
    };
    let topic = BranchName::from("topic");

    let refused = delete_at(url, &topic, (&checked, &login), &Default::default())
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("moved"), "{refused:#}");
    let kept = git(&remote, &["rev-parse", "refs/heads/topic"]);
    assert_eq!(CommitId::from(kept.trim()), pushed);
    delete_at(url, &topic, (&pushed, &login), &Default::default())
        .await
        .unwrap();
    assert_eq!(git(&remote, &["branch", "--list", "topic"]), "");
}

#[tokio::test]
async fn a_sha1_branch_that_moved_after_its_check_is_kept() {
    moved_after_its_check("sha1").await;
}

#[tokio::test]
async fn a_sha256_branch_that_moved_after_its_check_is_kept() {
    moved_after_its_check("sha256").await;
}

#[tokio::test]
async fn git_leaves_out_the_git_variables_the_process_inherits() {
    let inherited = crate::env::Environment::from_iter([
        ("GIT_CONFIG_COUNT", "1"),
        ("GIT_CONFIG_KEY_0", "url.file:///decoy.git.insteadOf"),
        ("GIT_CONFIG_VALUE_0", "file:///remote.git"),
        ("LANG", "C.UTF-8"),
    ]);
    let scratch = Scratch::create("file:///remote.git", "sha1", &inherited)
        .await
        .unwrap();
    let push = scratch.git();
    let removed: Vec<_> = (push.as_std().get_envs())
        .filter(|(_, value)| value.is_none())
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .collect();
    scratch.close().await.unwrap();
    for name in ["GIT_CONFIG_COUNT", "GIT_CONFIG_KEY_0", "GIT_CONFIG_VALUE_0"] {
        assert!(removed.iter().any(|removed| removed == name), "{removed:?}");
    }
    assert!(
        !removed.iter().any(|removed| removed == "LANG"),
        "{removed:?}"
    );
}

/// A push whose credential cache the test plays.
async fn with_a_played_cache() -> (Scratch, UnixListener) {
    let scratch = Scratch::create("file:///remote.git", "sha1", &Default::default())
        .await
        .unwrap();
    let cache = UnixListener::bind(scratch.socket()).unwrap();
    (scratch, cache)
}

/// The next client of `cache`, which waits for its answer. A paused clock
/// stands still until it connects, as it does during any blocking task.
async fn next_client(cache: &UnixListener) -> UnixStream {
    let cache = cache.try_clone().unwrap();
    let accepted = tokio::task::spawn_blocking(move || cache.accept());
    accepted.await.unwrap().unwrap().0
}

/// Reads the request of `client` through the line `last`, then closes the
/// connection. Closing sooner would kill a client that is still writing, and
/// macOS can lose the end of the stream.
async fn answer_after(last: &'static str, client: UnixStream) -> Vec<String> {
    let read = tokio::task::spawn_blocking(move || {
        let mut request = Vec::new();
        for line in io::BufRead::lines(io::BufReader::new(client)) {
            request.push(line?);
            if request.last().is_some_and(|line| line == last) {
                break;
            }
        }
        io::Result::Ok(request)
    });
    let request = read.await.unwrap().unwrap();
    assert_eq!(request.last().map(String::as_str), Some(last));
    request
}

#[tokio::test]
async fn a_cache_that_never_takes_the_login_fails_the_push_and_is_named() {
    let (scratch, cache) = with_a_played_cache().await;
    tokio::time::pause();
    let login = GitLogin {
        username: "token",
        password: "secret".into(),
    };
    let started = tokio::time::Instant::now();
    let (cached, _client) = tokio::join!(scratch.cache(&login), next_client(&cache));
    let error = format!("{:#}", cached.unwrap_err());
    assert!(
        started.elapsed() < crate::TIMEOUT,
        "{:?}",
        started.elapsed()
    );
    assert!(
        error.contains("credential approve` did not finish"),
        "{error}"
    );
    assert!(!error.contains("secret"), "{error}");
}

#[tokio::test]
async fn a_cache_that_never_stops_fails_the_push_and_is_named() {
    let (scratch, cache) = with_a_played_cache().await;
    tokio::time::pause();
    let directory = scratch.directory.path().to_owned();
    let started = tokio::time::Instant::now();
    let (closed, _clients) = tokio::join!(scratch.close(), async {
        let first = next_client(&cache).await;
        tokio::time::advance(2 * STOP_TIMEOUT).await;
        (first, next_client(&cache).await)
    });
    let error = format!("{:#}", closed.unwrap_err());
    assert!(
        started.elapsed() < crate::TIMEOUT,
        "{:?}",
        started.elapsed()
    );
    assert!(error.contains("credential-cache --socket"), "{error}");
    assert!(error.contains("did not finish"), "{error}");
    assert!(!directory.exists(), "{}", directory.display());
}

#[tokio::test]
async fn the_cache_learns_where_a_request_ends_without_the_end_of_the_stream() {
    let scratch = Scratch::create(
        "https://forge.example/remote.git",
        "sha1",
        &Default::default(),
    )
    .await
    .unwrap();
    let cache = UnixListener::bind(scratch.socket()).unwrap();
    let login = GitLogin {
        username: "token",
        password: "secret".into(),
    };
    let (cached, request) = tokio::join!(scratch.cache(&login), async {
        answer_after("", next_client(&cache).await).await
    });
    cached.unwrap();
    assert_eq!(request[0], "action=store");
    assert!(request.iter().any(|line| line == "password=secret"));
}

#[tokio::test]
async fn a_cache_that_missed_the_request_to_stop_is_asked_again() {
    let (scratch, cache) = with_a_played_cache().await;
    tokio::time::pause();
    let (closed, _missed) = tokio::join!(scratch.close(), async {
        let missed = next_client(&cache).await;
        tokio::time::advance(2 * STOP_TIMEOUT).await;
        tokio::time::resume();
        answer_after("action=exit", next_client(&cache).await).await;
        missed
    });
    closed.unwrap();
}

struct Remote {
    _root: tempfile::TempDir,
    work: std::path::PathBuf,
    bare: std::path::PathBuf,
    url: String,
}

impl Remote {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let (work, bare) = (root.path().join("work"), root.path().join("remote.git"));
        git(root.path(), &["init", "--quiet", work.to_str().unwrap()]);
        git(
            root.path(),
            &["init", "--quiet", "--bare", bare.to_str().unwrap()],
        );
        let url = format!("file://{}", bare.display());
        Self {
            _root: root,
            work,
            bare,
            url,
        }
    }

    /// A commit only the work repository holds.
    fn commit(&self, file: &str) -> CommitId {
        std::fs::write(self.work.join(file), "text\n").unwrap();
        git(&self.work, &["add", file]);
        git_with_identity(&self.work, &["commit", "--quiet", "-m", file]);
        CommitId::from(git(&self.work, &["rev-parse", "HEAD"]).trim())
    }

    async fn push(&self, updates: &[RefUpdate]) -> UpdateOutcome {
        let login = GitLogin {
            username: "token",
            password: "secret".into(),
        };
        update_at(&self.url, &self.work, updates, &login, &Default::default())
            .await
            .unwrap()
    }

    async fn update(&self, expected: Option<&CommitId>, new: Option<&CommitId>) -> UpdateOutcome {
        self.push(&[queue_update(expected, new)]).await
    }

    fn at(&self, reference: &str) -> Option<CommitId> {
        let listed = git(
            &self.bare,
            &["for-each-ref", "--format=%(objectname)", reference],
        );
        (!listed.trim().is_empty()).then(|| CommitId::from(listed.trim()))
    }

    fn branch(&self) -> Option<CommitId> {
        self.at(QUEUE)
    }
}

const QUEUE: &str = "refs/heads/queue";
const RECORD: &str = "refs/shoal/queue";

fn queue_update(expected: Option<&CommitId>, new: Option<&CommitId>) -> RefUpdate {
    update_of(QUEUE, expected, new)
}

fn update_of(reference: &str, expected: Option<&CommitId>, new: Option<&CommitId>) -> RefUpdate {
    RefUpdate {
        reference: reference.to_owned(),
        expected: expected.cloned(),
        new: new.cloned(),
    }
}

fn moved() -> UpdateOutcome {
    UpdateOutcome::Moved(vec![QUEUE.to_owned()])
}

#[tokio::test]
async fn an_update_moves_the_branch_only_from_the_expected_commit() {
    let remote = Remote::new();
    let (first, second, third) = (remote.commit("a"), remote.commit("b"), remote.commit("c"));

    assert_eq!(
        remote.update(None, Some(&first)).await,
        UpdateOutcome::Updated
    );
    assert_eq!(remote.branch(), Some(first.clone()));
    assert_eq!(remote.update(None, Some(&second)).await, moved());
    assert_eq!(remote.update(Some(&second), Some(&third)).await, moved());
    assert_eq!(remote.branch(), Some(first.clone()));

    assert_eq!(
        remote.update(Some(&first), Some(&third)).await,
        UpdateOutcome::Updated
    );
    assert_eq!(remote.branch(), Some(third.clone()));
    assert_eq!(remote.update(Some(&first), None).await, moved());
    assert_eq!(remote.branch(), Some(third.clone()));
    assert_eq!(
        remote.update(Some(&third), None).await,
        UpdateOutcome::Updated
    );
    assert_eq!(remote.branch(), None);
    assert_eq!(remote.update(Some(&third), None).await, moved());
}

#[tokio::test]
async fn refs_of_one_push_move_together_or_not_at_all() {
    let remote = Remote::new();
    let (first, second) = (remote.commit("a"), remote.commit("b"));
    let both = [
        queue_update(None, Some(&first)),
        update_of(RECORD, None, Some(&first)),
    ];
    assert_eq!(remote.push(&both).await, UpdateOutcome::Updated);

    let one_stale = [
        queue_update(Some(&second), Some(&second)),
        update_of(RECORD, Some(&first), Some(&second)),
    ];
    assert_eq!(remote.push(&one_stale).await, moved());
    assert_eq!(
        (remote.at(QUEUE), remote.at(RECORD)),
        (Some(first.clone()), Some(first))
    );
}

#[tokio::test]
async fn a_ref_at_its_new_commit_counts_as_updated_whatever_was_expected() {
    let remote = Remote::new();
    let (first, second) = (remote.commit("a"), remote.commit("b"));
    assert_eq!(
        remote.update(None, Some(&first)).await,
        UpdateOutcome::Updated
    );
    assert_eq!(
        remote.update(Some(&second), Some(&first)).await,
        UpdateOutcome::Updated
    );
    assert_eq!(remote.branch(), Some(first));
}

#[tokio::test]
async fn a_push_the_forge_refuses_names_its_reason_and_moves_nothing() {
    let remote = Remote::new();
    let (first, second) = (remote.commit("a"), remote.commit("b"));
    assert_eq!(
        remote.update(None, Some(&first)).await,
        UpdateOutcome::Updated
    );
    let hook = remote.bare.join("hooks/pre-receive");
    std::fs::write(&hook, "#!/bin/sh\necho 'protected branch' >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();

    let both = [
        queue_update(Some(&first), Some(&second)),
        update_of(RECORD, None, Some(&second)),
    ];
    let UpdateOutcome::Refused(refused) = remote.push(&both).await else {
        panic!("the forge took a push its hook declined");
    };
    assert!(
        refused.iter().any(|refusal| refusal.starts_with(QUEUE)),
        "{refused:?}"
    );
    assert_eq!((remote.branch(), remote.at(RECORD)), (Some(first), None));
}

#[tokio::test]
async fn a_ref_that_moves_while_the_forge_updates_counts_as_moved() {
    let remote = Remote::new();
    let (first, second, third) = (remote.commit("a"), remote.commit("b"), remote.commit("c"));
    let both = [
        queue_update(None, Some(&first)),
        update_of(RECORD, None, Some(&third)),
    ];
    assert_eq!(remote.push(&both).await, UpdateOutcome::Updated);
    // The hook runs after Git read the remote's refs and before it updates them.
    let hook = remote.bare.join("hooks/pre-receive");
    let script = format!("#!/bin/sh\nenv -u GIT_QUARANTINE_PATH git update-ref {QUEUE} {third}\n");
    std::fs::write(&hook, script).unwrap();
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();

    let both = [
        queue_update(Some(&first), Some(&second)),
        update_of(RECORD, Some(&third), Some(&second)),
    ];
    assert_eq!(remote.push(&both).await, moved());
    assert_eq!(
        (remote.branch(), remote.at(RECORD)),
        (Some(third.clone()), Some(third))
    );
}
