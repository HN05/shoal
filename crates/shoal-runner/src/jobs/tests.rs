use super::*;

#[test]
fn a_failed_runner_is_tried_again_once_its_wait_passed() {
    let failed = Instant::now();
    assert!(retry_due(None, failed));
    assert!(!retry_due(
        Some(failed),
        failed + RUNNER_CHANGE_RETRY_DELAY / 2
    ));
    assert!(retry_due(Some(failed), failed + RUNNER_CHANGE_RETRY_DELAY));
}

#[test]
fn a_full_permit_pool_holds_jobs_back_a_moment() {
    let found = Instant::now();
    assert!(!still_busy(None, found));
    assert!(still_busy(Some(found), found + PERMITS_BUSY_FOR / 2));
    assert!(!still_busy(Some(found), found + PERMITS_BUSY_FOR));
}

#[test]
fn a_run_is_read_once_per_interval_until_it_is_found_finished() {
    let read = Instant::now();
    let mut check = RunCheck::default();
    assert!(check.due(read));
    check.read = Some(read);
    assert!(!check.due(read + RUN_READ_INTERVAL / 2));
    assert!(check.due(read + RUN_READ_INTERVAL));
    check.finished = Some(read);
    assert!(!check.due(read + RUN_READ_INTERVAL));
}
