use super::*;
use crate::lifecycle::tests::fixture_with_hook;
use crate::model::{HoldPlacer, Workspace};
use crate::removal::{InspectionPolicy, NOTHING};
use crate::stand_in::Fixture;
use crate::state::WorkspaceState;
use shoal_protocol::space_names::SpaceSelector;

/// One of each cause, every other one reported, some with the children
/// their caller confirmed.
pub(super) fn samples() -> Vec<StartedRemoval> {
    let causes = [
        "requested",
        "manual",
        "idle",
        "issue",
        "pr",
        "completion",
        "missing_directory",
        "disk_space",
        "merged",
        "removed",
        "parent",
        "repository",
        "parent_completion",
        "start_failed",
        "blocker",
        "absorbed",
    ];
    let samples: Vec<serde_json::Value> = (causes.iter().zip(0..))
        .map(|(cause, number)| {
            let mut sample = serde_json::json!({
                "space_id": format!("space-{number}"),
                "cause": cause,
                "unused_only": number % 3 == 0,
                "attempts": number % 4 + 1,
                "attempted_at": number + 1,
                "reported": number % 2 == 1,
                "confirmed": null,
            });
            if number % 4 == 1 {
                sample["confirmed"] = serde_json::json!([format!("child-{number}")]);
            }
            sample
        })
        .collect();
    serde_json::from_value(samples.into()).unwrap()
}

fn started(attempts: u32) -> StartedRemoval {
    StartedRemoval {
        space_id: "space".into(),
        cause: EventCause::Idle,
        unused_only: false,
        confirmed: None,
        attempts,
        attempted_at: UnixTime::from_seconds(1000),
        reported: false,
    }
}

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(1000 + seconds)
}

#[test]
fn a_retry_waits_a_minute_after_the_first_attempt() {
    let first = started(1);
    assert_eq!(decide(&first, false, None, at(59)), Next::Wait);
    assert_eq!(decide(&first, false, None, at(60)), Next::Retry);
}

#[test]
fn each_failed_attempt_doubles_the_wait_up_to_an_hour() {
    assert_eq!(decide(&started(3), false, None, at(239)), Next::Wait);
    assert_eq!(decide(&started(3), false, None, at(240)), Next::Retry);
    assert_eq!(decide(&started(30), false, None, at(3600)), Next::Retry);
}

#[test]
fn a_removal_under_way_waits_whatever_else_happened() {
    let held = Some(TakenBack::Held);
    assert_eq!(decide(&started(1), true, held, at(3600)), Next::Wait);
}

#[test]
fn a_space_taken_back_abandons_its_removal_at_once() {
    let agent = Some(TakenBack::AgentStarted);
    assert_eq!(
        decide(&started(1), false, agent, at(0)),
        Next::Abandon(TakenBack::AgentStarted)
    );
}

/// A workspace whose pre-remove hook fails until the file `pass` exists
/// beside the repository.
async fn failing_until_passed() -> (Fixture, Workspace) {
    fixture_with_hook("hooks.pre_remove", |root| {
        format!("[ -e '{}' ]", root.join("pass").display())
    })
    .await
}

async fn remove(manager: &Fixture, workspace: &Workspace) -> Result<()> {
    let selector = SpaceSelector::id(&workspace.id);
    (manager.spaces)
        .remove_selected(
            &**manager,
            &selector,
            NOTHING.clone(),
            InspectionPolicy::GitOnly,
        )
        .await
        .map(drop)
}

/// As if the retry delay of the workspace's started removal had passed.
async fn make_due(manager: &Fixture, workspace: &Workspace) {
    let id = workspace.id.clone();
    manager
        .store
        .write(move |tx| {
            let started = super::read_started(&tx.state(), &id).unwrap();
            let due = StartedRemoval {
                attempted_at: UnixTime::EPOCH,
                ..started
            };
            tx.put(&StartedWriter::new(), due);
            Ok(())
        })
        .await
        .unwrap();
}

async fn removal_failures(manager: &Fixture) -> usize {
    let notifications = manager.spaces.notifications.list(false, 100).await.unwrap();
    (notifications.iter())
        .filter(|notification| notification.kind == AlertKind::RemovalFailed)
        .count()
}

#[tokio::test]
async fn the_sweep_finishes_a_removal_that_failed() {
    let (manager, workspace) = failing_until_passed().await;
    remove(&manager, &workspace).await.unwrap_err();
    assert!(
        manager
            .spaces
            .removal_retry_at(&workspace.id)
            .await
            .is_some()
    );

    // Not yet due.
    manager
        .spaces
        .retry_started_removals(&*manager)
        .await
        .unwrap();
    assert!(workspace.path.exists());

    std::fs::write(manager.root.path().join("pass"), "").unwrap();
    make_due(&manager, &workspace).await;
    manager
        .spaces
        .retry_started_removals(&*manager)
        .await
        .unwrap();
    assert!(
        manager
            .spaces
            .find_space(&workspace.id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(!workspace.path.exists());
}

#[tokio::test]
async fn the_sweep_finishes_a_removal_the_daemon_s_stop_cut_short() {
    let (manager, workspace) = failing_until_passed().await;
    remove(&manager, &workspace).await.unwrap_err();
    std::fs::write(manager.root.path().join("pass"), "").unwrap();
    // As startup leaves a removal its daemon's stop cut short.
    let id = workspace.id.clone();
    manager
        .store
        .write(move |tx| {
            shoal_store::test_support::lifecycles::put_workspace(
                tx,
                &id,
                WorkspaceState::Removing,
            )?;
            super::super::fail_interrupted_removals(tx, &[])
        })
        .await
        .unwrap();
    let failed = manager.spaces.workspace_by_id(&workspace.id).await.unwrap();
    let error = failed.repository.worktree.error.unwrap_or_default();
    assert!(error.ends_with("Shoal tries it again"), "{error}");

    make_due(&manager, &workspace).await;
    manager
        .spaces
        .retry_started_removals(&*manager)
        .await
        .unwrap();
    assert!(!workspace.path.exists());
}

#[tokio::test]
async fn a_hold_placed_after_a_failure_keeps_the_space() {
    let (manager, workspace) = failing_until_passed().await;
    remove(&manager, &workspace).await.unwrap_err();
    std::fs::write(manager.root.path().join("pass"), "").unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    (manager.spaces)
        .acquire_hold(&*manager, &selector, "keep".into(), None, HoldPlacer::User)
        .await
        .unwrap();
    make_due(&manager, &workspace).await;
    manager
        .spaces
        .retry_started_removals(&*manager)
        .await
        .unwrap();
    assert!(workspace.path.exists());
    assert!(
        manager
            .spaces
            .removal_retry_at(&workspace.id)
            .await
            .is_none()
    );
}

#[tokio::test]
async fn the_user_hears_once_that_a_removal_keeps_failing() {
    let (manager, workspace) = failing_until_passed().await;
    remove(&manager, &workspace).await.unwrap_err();
    for _ in 1..REPORTED_AFTER + 2 {
        make_due(&manager, &workspace).await;
        manager
            .spaces
            .retry_started_removals(&*manager)
            .await
            .unwrap();
    }
    assert!(workspace.path.exists());
    assert_eq!(removal_failures(&manager).await, 1);
}

/// A retry of automatic cleanup takes only an unused worktree, as the
/// cleanup did: a process working there ends the retries and keeps it.
#[tokio::test]
async fn a_retried_cleanup_leaves_a_worktree_a_process_works_in() {
    let (manager, workspace) = failing_until_passed().await;
    let selector = SpaceSelector::id(&workspace.id);
    let snapshot = (manager.spaces)
        .cleanup_snapshot(&*manager, &workspace.id)
        .await
        .unwrap()
        .unwrap();
    (manager.spaces)
        .remove_idle(&*manager, &selector, snapshot)
        .await
        .unwrap_err();
    std::fs::write(manager.root.path().join("pass"), "").unwrap();
    let mut working = tokio::process::Command::new("sleep")
        .arg("600")
        .current_dir(&workspace.path)
        .kill_on_drop(true)
        .spawn()
        .unwrap();

    make_due(&manager, &workspace).await;
    manager
        .spaces
        .retry_started_removals(&*manager)
        .await
        .unwrap();
    assert!(workspace.path.exists());
    assert!(
        manager
            .spaces
            .removal_retry_at(&workspace.id)
            .await
            .is_none()
    );
    working.kill().await.unwrap();
}

/// What a later check of the attempt refused stays: the hook's new file
/// is work the user never confirmed deleting, so no retry follows.
#[tokio::test]
async fn a_check_that_refuses_after_the_attempt_began_ends_it() {
    let (manager, workspace) =
        crate::lifecycle::tests::fixture_with_removal_hook("echo note >> draft").await;
    let error = remove(&manager, &workspace).await.unwrap_err();
    assert!(
        format!("{error:#}").contains("during removal hooks"),
        "{error:#}"
    );
    assert!(
        manager
            .spaces
            .removal_retry_at(&workspace.id)
            .await
            .is_none()
    );
}

/// A space created below it after a failure is new work its removal never
/// saw, so the retries end and the space stays.
#[tokio::test]
async fn a_space_created_below_after_a_failure_keeps_the_space() {
    let (manager, workspace) = failing_until_passed().await;
    remove(&manager, &workspace).await.unwrap_err();
    std::fs::write(manager.root.path().join("pass"), "").unwrap();
    let repository = (manager.find_repository(workspace.repository_id()))
        .await
        .unwrap();
    (manager.chat("notes", "chat", Some(&repository), Some(&workspace.id))).await;
    make_due(&manager, &workspace).await;
    manager
        .spaces
        .retry_started_removals(&*manager)
        .await
        .unwrap();
    assert!(workspace.path.exists());
    assert!(
        manager
            .spaces
            .removal_retry_at(&workspace.id)
            .await
            .is_none()
    );
}

/// A retry that fails before its first checks pass still counts, so it
/// waits its delay and reaches the user once it keeps failing.
#[tokio::test]
async fn a_retry_that_fails_its_first_checks_waits_and_is_reported() {
    let (manager, workspace) = failing_until_passed().await;
    remove(&manager, &workspace).await.unwrap_err();
    // Git can no longer read the worktree, which its first checks need.
    let admin_dir = workspace.checkout.git_dir().unwrap();
    std::fs::write(admin_dir.join("HEAD"), "garbage\n").unwrap();
    for _ in 1..REPORTED_AFTER {
        make_due(&manager, &workspace).await;
        manager
            .spaces
            .retry_started_removals(&*manager)
            .await
            .unwrap();
    }
    let retry_at = manager
        .spaces
        .removal_retry_at(&workspace.id)
        .await
        .unwrap();
    assert!(retry_at > UnixTime::now(), "{retry_at}");
    assert_eq!(removal_failures(&manager).await, 1);
}

/// A retry takes only the spaces below that the first attempt's caller
/// confirmed: one moved below since refuses it, which ends the retries.
#[tokio::test]
async fn a_retry_refuses_a_space_below_its_caller_never_confirmed() {
    let (manager, workspace) = failing_until_passed().await;
    let selector = SpaceSelector::id(&workspace.id);
    (manager.spaces)
        .remove_selected(
            &*manager,
            &selector,
            crate::removal::UnsavedWork::taking(Vec::new()),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap_err();
    std::fs::write(manager.root.path().join("pass"), "").unwrap();
    let repository = (manager.find_repository(workspace.repository_id()))
        .await
        .unwrap();
    let moved = manager.chat("notes", "chat", Some(&repository), None).await;
    (manager.spaces)
        .reparent(&*manager, &moved.id, &workspace.id, &SpaceId::root())
        .await
        .unwrap();

    make_due(&manager, &workspace).await;
    manager
        .spaces
        .retry_started_removals(&*manager)
        .await
        .unwrap();
    assert!(workspace.path.exists());
    assert!(
        manager
            .spaces
            .find_space(&moved.id)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        manager
            .spaces
            .removal_retry_at(&workspace.id)
            .await
            .is_none()
    );
}

/// A Git error at the last check is a failure to carry the removal out,
/// not a refusal: the removal stays started for a retry.
#[tokio::test]
async fn a_git_error_at_the_last_check_keeps_the_removal_started() {
    let (manager, workspace) = crate::lifecycle::tests::fixture_with_removal_hook(
        "echo garbage > \"$(git rev-parse --git-dir)/HEAD\"",
    )
    .await;
    let error = remove(&manager, &workspace).await.unwrap_err();
    assert!(!super::is_refusal(&error), "{error:#}");
    assert!(
        manager
            .spaces
            .removal_retry_at(&workspace.id)
            .await
            .is_some()
    );
}
