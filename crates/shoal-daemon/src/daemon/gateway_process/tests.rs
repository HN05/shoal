use super::*;

#[test]
fn a_gateway_that_exits_quickly_waits_longer_each_time_and_a_settled_one_none() {
    let mut restarts = Restarts::default();
    let quick = Duration::from_secs(1);
    let first = restarts.after(quick);
    let second = restarts.after(quick);
    assert!(
        first > Duration::ZERO && second > first,
        "{first:?} then {second:?}"
    );

    assert_eq!(restarts.after(SETTLED_AFTER), Duration::ZERO);
    assert_eq!(restarts.after(quick), first);
}
