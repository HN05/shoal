use super::*;

const HOST: &str = "forge.test";
const BOUND: Duration = Duration::from_secs(30);

fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

/// Whether a request at `now` gets through, and whether as the check after
/// a hold.
fn admitted(holds: &Holds, now: Instant) -> Option<bool> {
    let admission = holds.admit(HOST, now, BOUND).ok()?;
    let probe = admission.probe.is_some();
    // An admission dropped without an outcome frees the check for the next.
    Some(probe)
}

/// Fail a request let through at `at`, which must get through.
fn unreached(holds: &Holds, at: Instant) {
    holds.admit(HOST, at, BOUND).unwrap().unreached(at);
}

#[test]
fn a_failure_holds_the_host_for_thirty_seconds() {
    let (holds, start) = (Holds::default(), Instant::now());
    assert_eq!(admitted(&holds, start), Some(false));
    unreached(&holds, start);
    let refused = holds.admit("FORGE.test", start + secs(29), BOUND).err();
    assert_eq!(refused.map(|refused| refused.host), Some(HOST.to_owned()));
    assert_eq!(admitted(&holds, start + secs(30)), Some(true));
}

#[test]
fn each_further_failure_doubles_the_hold_up_to_five_minutes() {
    let (holds, mut now) = (Holds::default(), Instant::now());
    unreached(&holds, now);
    for length in [60, 120, 240, 300, 300] {
        now += hold_length(holds.lock().hosts[HOST].failures);
        unreached(&holds, now);
        assert_eq!(hold_length(holds.lock().hosts[HOST].failures), secs(length));
        assert!(holds.admit(HOST, now + secs(length - 1), BOUND).is_err());
    }
}

#[test]
fn others_fail_at_once_while_one_request_checks_the_host() {
    let (holds, start) = (Holds::default(), Instant::now());
    unreached(&holds, start);
    let probe = holds.admit(HOST, start + secs(30), BOUND).unwrap();
    assert!(probe.probe.is_some());
    assert!(holds.admit(HOST, start + secs(31), BOUND).is_err());
    probe.answered();
    assert_eq!(admitted(&holds, start + secs(32)), Some(false));
}

#[test]
fn an_answer_resets_the_backoff() {
    let (holds, start) = (Holds::default(), Instant::now());
    unreached(&holds, start);
    unreached(&holds, start + secs(30));
    holds
        .admit(HOST, start + secs(90), BOUND)
        .unwrap()
        .answered();
    unreached(&holds, start + secs(91));
    assert_eq!(hold_length(holds.lock().hosts[HOST].failures), secs(30));
}

#[test]
fn failures_of_requests_sent_before_the_hold_leave_it_as_it_is() {
    let (holds, start) = (Holds::default(), Instant::now());
    let earlier = holds.admit(HOST, start, BOUND).unwrap();
    unreached(&holds, start);
    earlier.unreached(start + secs(1));
    assert_eq!(holds.lock().hosts[HOST].until, start + secs(30));
}

#[test]
fn a_check_without_an_outcome_lets_the_next_request_check() {
    let (holds, start) = (Holds::default(), Instant::now());
    unreached(&holds, start);
    assert_eq!(admitted(&holds, start + secs(30)), Some(true));
    assert_eq!(admitted(&holds, start + secs(31)), Some(true));
}

#[test]
fn a_check_that_outlasts_its_bound_lets_the_next_request_check() {
    let (holds, start) = (Holds::default(), Instant::now());
    unreached(&holds, start);
    let _hanging = holds.admit(HOST, start + secs(30), BOUND).unwrap();
    assert!(holds.admit(HOST, start + secs(59), BOUND).is_err());
    assert_eq!(admitted(&holds, start + secs(60)), Some(true));
}

#[test]
fn a_check_that_outlasted_its_bound_never_frees_the_one_after_it() {
    let (holds, start) = (Holds::default(), Instant::now());
    unreached(&holds, start);
    let outlasted = holds.admit(HOST, start + secs(30), BOUND).unwrap();
    let later = holds.admit(HOST, start + secs(60), BOUND).unwrap();
    assert!(later.probe.is_some());
    drop(outlasted);
    assert!(holds.admit(HOST, start + secs(61), BOUND).is_err());
    drop(later);
    assert_eq!(admitted(&holds, start + secs(62)), Some(true));
}
