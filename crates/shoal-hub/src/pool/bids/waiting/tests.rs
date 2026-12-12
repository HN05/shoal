use std::time::Duration;

use tokio::time::Instant;

use super::{Waiting, waiting};

fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

#[test]
fn a_call_waits_for_a_window_that_closes_before_it_must_answer() {
    let now = Instant::now();
    let (closing, answer_by) = (now + secs(1), now + secs(2));
    let expected = Waiting::Arbitrate(closing);
    assert_eq!(waiting(closing, answer_by, now), expected);
    assert_eq!(
        waiting(answer_by, answer_by, now),
        Waiting::Arbitrate(answer_by)
    );
}

#[test]
fn a_call_answers_pending_for_a_window_that_closes_after_it_must_answer() {
    let now = Instant::now();
    let (closing, answer_by) = (now + secs(300), now + secs(2));
    assert_eq!(
        waiting(closing, answer_by, now),
        Waiting::Pending(answer_by)
    );
}

#[test]
fn a_call_answers_pending_for_a_window_that_closed_without_a_grant() {
    let now = Instant::now();
    let (closing, answer_by) = (now - secs(1), now + secs(1));
    assert_eq!(
        waiting(closing, answer_by, now),
        Waiting::Pending(answer_by)
    );
    assert_eq!(waiting(now, answer_by, now), Waiting::Pending(answer_by));
}
