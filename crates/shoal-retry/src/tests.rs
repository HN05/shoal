use std::time::Duration;

use backon::ExponentialBuilder;
use tokio::time::Instant;

use super::{Delays, delay_before, until_ok, until_ok_with};

fn policy() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(30))
        .with_max_delay(Duration::from_secs(15 * 60))
        .with_max_times(2)
}

#[test]
fn each_attempt_waits_twice_the_one_before_up_to_the_cap() {
    let delays: Vec<u64> = (1..=8)
        .map(|attempt| delay_before(policy(), attempt).as_secs())
        .collect();
    assert_eq!(delays, [30, 60, 120, 240, 480, 900, 900, 900]);
}

#[test]
fn attempt_zero_waits_as_long_as_the_first() {
    assert_eq!(delay_before(policy(), 0), delay_before(policy(), 1));
}

#[test]
fn an_attempt_past_any_growth_waits_the_cap() {
    assert_eq!(
        delay_before(policy(), u32::MAX),
        Duration::from_secs(15 * 60)
    );
}

#[test]
fn a_policy_without_a_cap_saturates() {
    let uncapped = policy().without_max_delay();
    assert_eq!(delay_before(uncapped, u32::MAX), Duration::MAX);
}

#[test]
fn delays_grow_to_the_cap_and_start_over_once_reset() {
    let mut delays = Delays::new(policy());
    let taken: Vec<u64> = (0..7).map(|_| delays.take().as_secs()).collect();
    assert_eq!(taken, [30, 60, 120, 240, 480, 900, 900]);
    delays.reset();
    assert_eq!(delays.take(), Duration::from_secs(30));
}

#[tokio::test(start_paused = true)]
async fn until_ok_waits_each_delay_between_failures_however_many() {
    let started = Instant::now();
    let mut failures = 0;
    let attempt = || {
        failures += 1;
        let tried = failures;
        async move { if tried <= 5 { Err(()) } else { Ok(tried) } }
    };
    assert_eq!(until_ok(policy(), attempt).await, 6);
    assert_eq!(started.elapsed().as_secs(), 30 + 60 + 120 + 240 + 480);
}

#[tokio::test(start_paused = true)]
async fn until_ok_with_hands_back_its_context() {
    let started = Instant::now();
    let attempt = |mut tried: Vec<u32>| async move {
        tried.push(1);
        let outcome = if tried.len() < 3 {
            Err(())
        } else {
            Ok(tried.len())
        };
        (tried, outcome)
    };
    let (tried, value) = until_ok_with(policy(), Vec::new(), attempt).await;
    assert_eq!((tried.len(), value), (3, 3));
    assert_eq!(started.elapsed().as_secs(), 30 + 60);
}

#[test]
fn delays_are_whole_milliseconds() {
    let policy = ExponentialBuilder::new()
        .with_min_delay(Duration::from_millis(100))
        .with_max_delay(Duration::from_secs(1));
    let delays: Vec<Duration> = (1..=5)
        .map(|attempt| delay_before(policy, attempt))
        .collect();
    let millis = [100, 200, 400, 800, 1000].map(Duration::from_millis);
    assert_eq!(delays, millis);
}
