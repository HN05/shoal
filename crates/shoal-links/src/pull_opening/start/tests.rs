use shoal_daemon_base::callers::Caller;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::links::pull_opening::{PullOpeningAction, PullOpeningEvent, PullOpeningStep};
use shoal_protocol::protocol::operations::{Ended, Failure, Outcome};

use crate::pull_opening::operation;
use crate::pull_opening::record::{PullOpeningRecord, PullOpeningState};
use crate::pull_opening::tests::{Started, opened, opening};
use crate::stand_in::fixture::Fixture;

fn interrupted_push() -> PullOpeningEvent {
    PullOpeningEvent::Failed {
        step: PullOpeningStep::Push,
        failure: Failure::PushFailed {
            message: "interrupted".to_owned(),
        },
    }
}

#[tokio::test]
async fn a_cancel_during_the_push_interrupts_the_worker_and_ends_the_opening() {
    let run = Started::begin().await;
    let worker = run.worker(1).await;
    let begun = run.step(&worker, PullOpeningEvent::Begun).await;
    let Ok(PullOpeningAction::Push { workspace, .. }) = begun else {
        panic!("{begun:?}");
    };
    assert_eq!(workspace, run.workspace.id);

    let links = &run.fixture.links;
    let cancelled = links.cancel_pull_opening(&run.operation).await.unwrap();
    assert_eq!(cancelled, Some(true));
    let ended = run.step(&worker, interrupted_push()).await;
    assert!(matches!(ended, Ok(PullOpeningAction::End)), "{ended:?}");
    worker.exit(1);
    let Ended::Failed(failure) = run.end().await else {
        panic!("a cancelled opening failed");
    };
    let message = failure.message().unwrap();
    assert!(message.contains("was cancelled"), "{message}");
    let forgotten = links.cancel_pull_opening(&run.operation).await.unwrap();
    assert_eq!(forgotten, None);
}

#[tokio::test]
async fn a_cancel_once_the_pr_opens_leaves_the_worker_to_finish() {
    let run = Started::begin().await;
    let worker = run.worker(1).await;
    let pushed = PullOpeningEvent::Pushed { held: false };
    run.step(&worker, pushed).await.unwrap();
    let links = &run.fixture.links;
    let cancelled = links.cancel_pull_opening(&run.operation).await.unwrap();
    assert_eq!(cancelled, Some(false));
    let opening = operation::recorded(&run.fixture.store.state(), run.id).unwrap();
    assert_eq!(opening.unwrap().state, PullOpeningState::Opening);
}

#[tokio::test]
async fn a_restarted_daemon_resumes_the_recorded_step_with_a_new_worker() {
    let run = Started::begin().await;
    let cut_off = run.worker(1).await;
    let pushed = PullOpeningEvent::Pushed { held: true };
    run.step(&cut_off, pushed).await.unwrap();

    let run = run.restart(&[]).await;

    let resumed = operation::recorded(&run.fixture.store.state(), run.id);
    let resumed = resumed.unwrap().unwrap();
    assert!(resumed.claimed && resumed.record.resumed);
    let stale = run.step(&cut_off, PullOpeningEvent::Begun).await;
    assert!(stale.is_err(), "{stale:?}");
    let worker = run.worker(1).await;
    let next = run.step(&worker, PullOpeningEvent::Begun).await;
    assert!(
        matches!(next, Ok(PullOpeningAction::Open { held: true, .. })),
        "{next:?}"
    );
}

#[tokio::test]
async fn the_asking_agent_hears_how_a_resumed_opening_ended() {
    let mut fixture = Fixture::new("").await;
    let workspace = fixture.workspace("work", "topic").await;
    let agent = Caller::of_space(workspace.id.clone());
    let run = Started::begin_in(fixture, workspace, &agent).await;
    let cut_off = run.worker(1).await;
    let pushed = PullOpeningEvent::Pushed { held: false };
    run.step(&cut_off, pushed).await.unwrap();

    let asked_from = run.workspace.id.clone();
    let run = run.restart(&[&asked_from]).await;
    let worker = run.worker(1).await;
    let reported = PullOpeningEvent::Opened { outcome: opened() };
    let ended = run.step(&worker, reported).await;
    assert!(matches!(ended, Ok(PullOpeningAction::End)), "{ended:?}");
    worker.exit(0);

    let end = run.end().await;
    assert!(
        matches!(&end, Ended::Succeeded(outcome) if matches!(**outcome, Outcome::Opened(_))),
        "{end:?}"
    );
    let told = run.daemon.told.lock().unwrap().clone();
    let [alert] = told.as_slice() else {
        panic!("{told:?}");
    };
    assert_eq!(
        (&alert.agent, alert.kind),
        (&Some(run.workspace.id.clone()), AlertKind::PullOpeningEnded)
    );
    assert!(alert.message.contains("opened "), "{}", alert.message);
}

#[tokio::test]
async fn a_failed_assignment_starts_no_worker_and_forgets_the_opening() {
    let mut fixture = Fixture::new("").await;
    let workspace = fixture.workspace("work", "topic").await;
    let links = &fixture.links;
    links.operations.fake_workers();
    fixture
        .store
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER reject_assignment BEFORE INSERT ON log
             WHEN NEW.kind='link_operations' AND NEW.body IS NOT NULL
             AND EXISTS (SELECT 1 FROM log WHERE kind=NEW.kind AND key=NEW.key)
             BEGIN SELECT RAISE(ABORT, 'worker assignment failed'); END;",
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let record = PullOpeningRecord {
        workspace: workspace.id.clone(),
        ..opening()
    };
    let repository = workspace.repository_id().clone();
    let daemon = std::sync::Arc::new(fixture.daemon);
    let error = links
        .record_pull_opening(daemon, &repository, record, (None, Caller::root()))
        .await
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("worker assignment failed"),
        "{error:#}"
    );
    assert!(!links.operations.runs_in(&workspace.id));
    assert!(operation::all(&fixture.store.state()).unwrap().is_empty());
}
