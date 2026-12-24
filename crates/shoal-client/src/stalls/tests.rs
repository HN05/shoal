use std::future::pending;

use tokio::{sync::oneshot, time::advance};

use super::*;

const LIMIT: Duration = Duration::from_secs(30);
const STALL: Duration = Duration::from_secs(65);

#[test]
fn a_slice_that_ends_late_counts_only_its_tolerance() {
    let slice = Duration::from_secs(1);
    assert_eq!(kept_up(slice, slice), slice);
    let busy = Duration::from_millis(1800);
    assert_eq!(kept_up(slice, busy), busy);
    assert_eq!(kept_up(slice, STALL), slice + TOLERANCE);
}

#[tokio::test(start_paused = true)]
async fn a_wait_this_process_keeps_up_through_fails_at_its_limit() {
    let waiting = Instant::now();
    assert_eq!(timeout(LIMIT, pending::<()>()).await, Err(Elapsed));
    assert_eq!(waiting.elapsed(), LIMIT);
}

#[tokio::test(start_paused = true)]
async fn an_answer_after_a_stall_longer_than_the_limit_arrives() {
    let (answer, answered) = oneshot::channel();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(10_500)).await;
        stall().await;
        tokio::time::sleep(Duration::from_secs(10)).await;
        answer.send("started").unwrap();
    });
    let waiting = Instant::now();
    assert_eq!(timeout(LIMIT, answered).await, Ok(Ok("started")));
    assert!(waiting.elapsed() > STALL + Duration::from_secs(20));
}

#[tokio::test(start_paused = true)]
async fn a_stall_leaves_the_rest_of_the_limit_to_run_out() {
    tokio::spawn(async {
        tokio::time::sleep(Duration::from_millis(10_500)).await;
        stall().await;
    });
    let waiting = Instant::now();
    assert_eq!(timeout(LIMIT, pending::<()>()).await, Err(Elapsed));
    let elapsed = waiting.elapsed();
    assert!(elapsed >= STALL + LIMIT - SLICE - TOLERANCE, "{elapsed:?}");
    assert!(elapsed < STALL + LIMIT, "{elapsed:?}");
}

/// Holds every task at once, as a machine stall holds every process.
async fn stall() {
    advance(STALL).await;
}
