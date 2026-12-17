use shoal_protocol::links::OpenOutcome;
use shoal_protocol::links::pull_opening::{PullOpeningAction, PullOpeningEvent};
use shoal_protocol::protocol::Body;
use shoal_protocol::protocol::operations::{Ended, Outcome};

use crate::pull_opening::tests::{Started, opened};

fn opened_pr(end: Ended) -> u64 {
    let Ended::Succeeded(outcome) = &end else {
        panic!("{end:?}");
    };
    let Outcome::Opened(OpenOutcome::Opened(pr)) = &**outcome else {
        panic!("{end:?}");
    };
    pr.item.number
}

#[tokio::test]
async fn a_lost_worker_s_replacement_takes_the_recorded_step_again() {
    let run = Started::begin().await;
    let lost = run.worker(1).await;
    let pushed = PullOpeningEvent::Pushed { held: false };
    run.step(&lost, pushed).await.unwrap();
    let stale = lost.order.id.clone();
    lost.exit(1);

    let replacement = run.worker(2).await;
    let links = &run.fixture.links;
    let begun = PullOpeningEvent::Begun;
    let refused = links.step_pull_opening(&*run.daemon, run.id, stale, begun);
    let refused = refused.await;
    assert!(refused.is_err(), "{refused:?}");
    let next = run.step(&replacement, PullOpeningEvent::Begun).await;
    assert!(
        matches!(next, Ok(PullOpeningAction::Open { .. })),
        "{next:?}"
    );
    let reported = PullOpeningEvent::Opened { outcome: opened() };
    run.step(&replacement, reported).await.unwrap();
    replacement.exit(1);
    assert_eq!(opened_pr(run.end().await), 9);
}

#[tokio::test]
async fn the_answer_a_lost_worker_never_reported_ends_the_opening() {
    let run = Started::begin().await;
    let worker = run.worker(1).await;
    let pushed = PullOpeningEvent::Pushed { held: false };
    run.step(&worker, pushed).await.unwrap();
    let links = &run.fixture.links;
    let request = links
        .operations
        .worker_request(worker.token.as_ref().unwrap());
    request.unwrap().answered(&Body::Opened(opened()));
    worker.exit(1);
    assert_eq!(opened_pr(run.end().await), 9);
}

#[tokio::test(start_paused = true)]
async fn repeated_loss_during_the_push_accepts_a_cancel_by_the_original_id() {
    let run = Started::begin().await;
    run.worker(1).await.exit(1);
    let second = run.worker(2).await;
    let next = run.step(&second, PullOpeningEvent::Begun).await;
    assert!(
        matches!(next, Ok(PullOpeningAction::Push { .. })),
        "{next:?}"
    );
    second.exit(1);
    let third = run.worker(3).await;

    let links = &run.fixture.links;
    let cancelled = links.cancel_pull_opening(&run.operation).await.unwrap();
    assert_eq!(cancelled, Some(true));
    links.operations.get(&run.operation).unwrap().interrupt();
    third.exit(1);
    let Ended::Failed(failure) = run.end().await else {
        panic!("a cancelled opening failed");
    };
    let message = failure.message().unwrap();
    assert!(message.contains("was cancelled"), "{message}");
}

#[tokio::test]
async fn a_cancelled_push_ends_once_its_interrupted_worker_exits() {
    let run = Started::begin().await;
    let worker = run.worker(1).await;
    run.step(&worker, PullOpeningEvent::Begun).await.unwrap();
    let links = &run.fixture.links;
    let cancelled = links.cancel_pull_opening(&run.operation).await.unwrap();
    assert_eq!(cancelled, Some(true));
    links.operations.get(&run.operation).unwrap().interrupt();
    worker.exit(1);
    let Ended::Failed(failure) = run.end().await else {
        panic!("a cancelled opening failed");
    };
    let message = failure.message().unwrap();
    assert!(message.contains("was cancelled"), "{message}");
}
