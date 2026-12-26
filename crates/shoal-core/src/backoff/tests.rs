use std::{cell::Cell, time::Duration};

use super::Backoff;

#[test]
fn waits_double_up_to_the_longest() {
    let mut backoff = Backoff::new(Duration::from_secs(1), Duration::from_secs(5));

    let waits: Vec<_> = (0..5).map(|_| backoff.next_wait().as_secs()).collect();

    assert_eq!(waits, [1, 2, 4, 5, 5]);
}

#[tokio::test(start_paused = true)]
async fn attempts_go_on_until_one_succeeds() {
    let backoff = Backoff::new(Duration::from_secs(1), Duration::from_secs(60));
    let (attempts, failures) = (Cell::new(0), Cell::new(0));
    let started = tokio::time::Instant::now();

    let attempt = || {
        attempts.set(attempts.get() + 1);
        std::future::ready(if attempts.get() < 3 { Err(()) } else { Ok(()) })
    };
    backoff
        .until_ok(attempt, |()| failures.set(failures.get() + 1))
        .await;

    assert_eq!((attempts.get(), failures.get()), (3, 2));
    assert_eq!(started.elapsed(), Duration::from_secs(3));
}
