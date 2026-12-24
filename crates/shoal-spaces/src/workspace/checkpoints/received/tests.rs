use super::*;
use crate::stand_in;
use shoal_core::test_support::{git, git_with_identity, repository};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use tokio::io::AsyncWriteExt;

async fn workspace() -> (stand_in::Fixture, Workspace) {
    let manager = stand_in::Fixture::with_config(crate::stand_in::CONFIG).await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    (manager, workspace)
}

fn at_head(workspace: &Workspace) -> SentCheckpoint {
    let head = git(&workspace.path, &["rev-parse", "HEAD"]);
    let head = shoal_refs::CommitId::from(head.trim());
    SentCheckpoint {
        branch: Some("topic".into()),
        head: head.clone(),
        commit: head,
        files_omitted: false,
        prerequisite: None,
        bundled: false,
    }
}

fn snapshot(workspace: &Workspace, tree: &str, message: &str) -> shoal_refs::CommitId {
    let commit = git_with_identity(
        &workspace.path,
        &["commit-tree", tree, "-p", "HEAD", "-m", message],
    );
    shoal_refs::CommitId::from(commit.trim())
}

#[tokio::test]
async fn a_retried_snapshot_of_the_same_files_finds_the_checkpoint_kept_first() {
    let (manager, workspace) = workspace().await;
    let files = git(&workspace.path, &["rev-parse", "HEAD^{tree}"]);
    let first = snapshot(&workspace, files.trim(), "first try");
    let retried = snapshot(&workspace, files.trim(), "retried");
    let empty = git(&workspace.path, &["mktree"]);
    let other_files = snapshot(&workspace, empty.trim(), "other files");
    let sent = |commit: &shoal_refs::CommitId| SentCheckpoint {
        commit: commit.clone(),
        ..at_head(&workspace)
    };
    let from = |machine: &'static str, commit| {
        let sent = sent(commit);
        returned(
            &workspace,
            (machine, &sent),
            UnixTime::now(),
            Duration::from_secs(60),
        )
    };
    let kept_first = from("laptop", &first);
    let space = workspace.id.clone();
    let kept = (manager.store)
        .write(move |tx| keep_returned(tx, &space, kept_first))
        .await
        .unwrap();
    let earlier = async |returned: Checkpoint| {
        (manager
            .spaces
            .earlier_return(&workspace.path, &returned)
            .await)
            .unwrap()
            .map(|earlier| earlier.number)
    };

    assert_eq!(earlier(from("laptop", &retried)).await, Some(kept.number));
    assert_eq!(earlier(from("desk", &retried)).await, None);
    assert_eq!(earlier(from("laptop", &other_files)).await, None);
}

#[tokio::test]
async fn work_sent_for_a_space_that_left_this_machine_keeps_no_checkpoint() {
    let (manager, workspace) = workspace().await;
    let sent = at_head(&workspace);
    let returned = returned(
        &workspace,
        ("laptop", &sent),
        UnixTime::now(),
        Duration::from_secs(60),
    );
    let gone = SpaceId::from("moved elsewhere".to_owned());

    let kept = (manager.store)
        .write(move |tx| keep_returned(tx, &gone, returned))
        .await;

    let error = format!("{:#}", kept.unwrap_err());
    assert!(error.contains("no longer on this machine"), "{error}");
    let selector = SpaceSelector::id(&workspace.id);
    let listed = (manager.spaces.checkpoints(&selector, None).await.unwrap()).unwrap();
    let named = |listed: &Checkpoint| listed.name.as_deref() == Some("From machine laptop");
    assert!(!listed.iter().any(named), "kept {listed:?}");
}

#[tokio::test]
async fn a_sent_bundle_becomes_a_checkpoint_of_the_workspace_named_for_its_machine() {
    let (manager, workspace) = workspace().await;
    let base = git(&workspace.path, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    git(
        &workspace.path,
        &["commit", "-q", "--allow-empty", "-m", "on the laptop"],
    );
    let commit = shoal_refs::CommitId::from(git(&workspace.path, &["rev-parse", "HEAD"]).trim());
    let reference = git::checkpoint::reference(&commit);
    git(
        &workspace.path,
        &["update-ref", &reference, commit.as_str()],
    );
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("sent.bundle");
    git::bundle::create(&workspace.path, &file, &reference, Some(&base))
        .await
        .unwrap();
    git(&workspace.path, &["reset", "-q", "--hard", &base]);
    git(&workspace.path, &["update-ref", "-d", &reference]);
    let sent = SentCheckpoint {
        head: commit.clone(),
        commit: commit.clone(),
        prerequisite: Some(base),
        bundled: true,
        ..at_head(&workspace)
    };
    let (mut sender, mut receiver) = UnixStream::pair().unwrap();
    sender
        .write_all(&std::fs::read(&file).unwrap())
        .await
        .unwrap();
    sender.shutdown().await.unwrap();
    drop(sender);

    let selector = SpaceSelector::id(&workspace.id);
    let sending = ("laptop", &sent);
    let (_, kept) = (manager.spaces)
        .keep_sent(&*manager.daemon(), &mut receiver, &selector, sending)
        .await
        .unwrap();
    let Kept::New(kept) = kept else {
        panic!("found an earlier checkpoint of new work");
    };

    assert_eq!(kept.commit, commit);
    let listed = (manager.spaces.checkpoints(&selector, None).await.unwrap()).unwrap();
    assert!(listed.iter().any(|listed| listed.number == kept.number));
    let held = git(
        &workspace.path,
        &["for-each-ref", "--format=%(objectname)", &reference],
    );
    assert_eq!(held.trim(), commit.as_str());
}

#[test]
fn the_agent_hears_the_checkpoint_and_the_commit_that_keep_the_returned_work() {
    let checkpoint = Checkpoint {
        worktree_id: "worktree".to_owned().into(),
        repository_id: "repository".to_owned().into(),
        number: CheckpointNumber::new(5),
        name: Some("From machine laptop".to_owned()),
        cause: CheckpointCause::Manual,
        branch: None,
        head: "0123456789abcdef0123456789abcdef01234567".into(),
        commit: "89abcdef0123456789abcdef0123456789abcdef".into(),
        files_omitted: false,
        created_at: UnixTime::from_seconds(0),
        expires_at: UnixTime::from_seconds(0),
    };
    let message = returned_message(&checkpoint, "laptop");
    assert!(message.contains("Machine laptop"), "{message}");
    assert!(message.contains("Checkpoint 5 keeps"), "{message}");
    assert!(message.contains("git diff HEAD 89abcde"), "{message}");
}

#[tokio::test]
async fn a_sender_hears_of_no_checkpoint_whose_record_is_not_on_the_disk() {
    let (manager, workspace) = workspace().await;
    let returned = returned(
        &workspace,
        ("laptop", &at_head(&workspace)),
        UnixTime::now(),
        Duration::from_secs(60),
    );
    let space = workspace.id.clone();
    let kept = (manager.store)
        .write(move |tx| keep_returned(tx, &space, returned))
        .await
        .unwrap();
    manager.store.fail_syncs();

    let answered = (manager.spaces)
        .answer_sent(
            &*manager.daemon(),
            &workspace,
            Kept::Earlier(kept),
            "laptop",
        )
        .await;

    let error = answered.expect_err("the sender keeps its copy");
    assert!(format!("{error:#}").contains("fails syncs"), "{error:#}");
}
