use std::collections::HashSet;

use super::{Failed, FailingDeliveries, GIVEN_UP_AFTER};
use crate::time::UnixTime;

const SECOND: std::time::Duration = std::time::Duration::from_secs(1);

#[test]
fn a_delivery_is_given_up_once_its_firing_failed_for_a_day() {
    let failing = FailingDeliveries::default();
    let start = UnixTime::now();

    assert_eq!(failing.failed(1, start), Failed::Retried);
    let almost = start + GIVEN_UP_AFTER - SECOND;
    assert_eq!(failing.failed(1, almost), Failed::Retried);
    assert_eq!(failing.failed(1, start + GIVEN_UP_AFTER), Failed::GivenUp);
}

#[test]
fn a_firing_or_a_forgotten_delivery_starts_its_day_again() {
    let failing = FailingDeliveries::default();
    let start = UnixTime::now();
    let later = start + GIVEN_UP_AFTER;
    failing.failed(1, start);
    failing.failed(2, start);

    failing.fired(1);
    failing.keep(&HashSet::new());

    assert_eq!(failing.failed(1, later), Failed::Retried);
    assert_eq!(failing.failed(2, later), Failed::Retried);
}
