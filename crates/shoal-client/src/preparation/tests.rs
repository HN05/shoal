use crate::preparation::{self, NewChild, NewWorkspace};
use crate::test_daemon::Connect as _;
use shoal_core::test_support::stalls::guard;
use shoal_daemon::test_daemon::{TestDaemon, fake};
use shoal_protocol::model::Workspace;
use shoal_protocol::protocol::operations::preparation::PreparationEvent;
use shoal_protocol::protocol::operations::{Failure, Progress, WorkspaceStart};
use shoal_protocol::removal::UnsavedWork;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::state::WorkspaceState;

#[tokio::test]
async fn an_app_creates_a_workspace_and_follows_its_setup_to_a_typed_failure() {
    let daemon = TestDaemon::start().await;
    let app = daemon.connector();
    let fail = async |operation: &str, failure| {
        daemon.fail_preparation(operation, failure).await;
    };
    let repository = daemon.repository.id.clone().into();
    let new = NewWorkspace {
        base: Some("HEAD".into()),
        ..NewWorkspace::new(repository, WorkspaceStart::Name("api".into()))
    };
    let preparing = preparation::create(&app, new, Default::default())
        .await
        .unwrap();
    let mut worker = fake::take(&preparing.operation().id);
    worker.stdout("installing").await;
    // A failed setup command leaves the workspace failed.
    (daemon.manager)
        .spaces
        .set_state(&preparing.workspace().id, WorkspaceState::Failed, None)
        .await
        .unwrap();
    let message = "setup command exited with status 2".to_owned();
    fail(&preparing.operation().id, Failure::SetupFailed { message }).await;
    worker.exit(0);
    let mut lines = Vec::new();
    let progress = |progress| match progress {
        Progress::Output { line, .. } => lines.push(line),
        Progress::Step { .. } => {}
    };
    let finished = guard("the preparation's end", preparing.finish(progress));
    let unprepared = finished.await.unwrap().unwrap_err();
    assert_eq!(lines, ["installing"]);
    assert_eq!(unprepared.workspace.name, "api");
    assert!(matches!(unprepared.failure, Failure::SetupFailed { .. }));
    assert!(!unprepared.set_up(), "setup awaits a retry");
    // A split whose post-setup hook fails after setup left it ready.
    let parent = daemon.workspace("parent").await;
    let split = NewChild {
        base: Some("HEAD".into()),
        ..NewChild::new(SpaceSelector::id(&parent.id), Some("child".into()))
    };
    let preparing = preparation::create(&app, split, Default::default())
        .await
        .unwrap();
    let worker = fake::take(&preparing.operation().id);
    let child = preparing.workspace().id.clone();
    (daemon.manager)
        .spaces
        .set_state(&child, WorkspaceState::Ready, None)
        .await
        .unwrap();
    let message = "post_setup exited with 1".to_owned();
    fail(&preparing.operation().id, Failure::HookFailed { message }).await;
    worker.exit(0);
    let finished = guard("the preparation's end", preparing.finish(|_| {}));
    let unprepared = finished.await.unwrap().unwrap_err();
    assert_eq!(unprepared.workspace.id, child);
    assert!(unprepared.set_up(), "the hook failed after setup");
}

/// The error of a start whose workspace `remove` takes before its preparation's
/// worker reports.
async fn removed_during_preparation(
    daemon: &TestDaemon,
    remove: impl AsyncFnOnce(&Workspace),
) -> String {
    let app = daemon.connector();
    let repository = daemon.repository.id.clone().into();
    let new = NewWorkspace {
        base: Some("HEAD".into()),
        ..NewWorkspace::new(repository, WorkspaceStart::Name("api".into()))
    };
    let preparing = preparation::create(&app, new, Default::default())
        .await
        .unwrap();
    let worker = fake::take(&preparing.operation().id);
    remove(preparing.workspace()).await;
    // The removal took the preparation's record, so the worker's report is
    // refused and the recovery of the worker ends the preparation.
    let reporter = format!("{}/1", preparing.operation().id);
    let spaces = &daemon.manager.spaces;
    let reported = spaces.step_preparation(reporter, PreparationEvent::Begun);
    assert!(reported.await.is_err());
    worker.exit(1);
    let finished = guard("the preparation's end", preparing.finish(|_| {}));
    format!("{:#}", finished.await.unwrap_err())
}

#[tokio::test]
async fn a_removal_during_preparation_fails_the_caller_without_recovery_commands() {
    let daemon = TestDaemon::start().await;
    let app = daemon.connector();
    let error = removed_during_preparation(&daemon, async |workspace| {
        let selector = SpaceSelector::id(&workspace.id);
        let removing = crate::removal::remove(&app, selector, UnsavedWork::All);
        removing.await.unwrap();
    });
    let error = error.await;
    assert!(
        error.contains("api was removed before its preparation finished"),
        "{error}"
    );
    assert!(!error.contains("shoal "), "{error}");
}

#[tokio::test]
async fn a_repository_removal_during_preparation_names_the_repository() {
    let daemon = TestDaemon::start().await;
    let app = daemon.connector();
    let repository = &daemon.repository.id;
    let error = removed_during_preparation(&daemon, async |_| {
        let removing = crate::repositories::remove(&app, repository.clone().into(), None, false);
        let removed = guard("the repository's removal", removing).await.unwrap();
        assert_eq!(removed.workspaces_removed, 1);
    });
    let error = error.await;
    let expected =
        format!("api was removed with its repository {repository} before its preparation finished");
    assert!(error.contains(&expected), "{error}");
}
