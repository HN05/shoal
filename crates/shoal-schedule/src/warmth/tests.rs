use super::*;

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn demand(limit: Option<u64>) -> Demand {
    Demand {
        cache: "dev".into(),
        limit: limit.map(Duration::from_secs),
    }
}

fn awaited(until: Option<i64>) -> AwaitedWarming {
    AwaitedWarming {
        cache: "dev".into(),
        until: until.map(at),
    }
}

#[test]
fn patience_bounds_a_wait_from_when_it_began() {
    let bounded = demand(Some(30));
    assert_eq!(bounded.awaited(at(100), at(129)), Some(awaited(Some(130))));
    assert_eq!(bounded.awaited(at(100), at(130)), None);
}

#[test]
fn work_without_patience_waits_for_nothing() {
    assert_eq!(demand(Some(0)).awaited(at(100), at(100)), None);
}

#[test]
fn work_with_endless_patience_waits_on() {
    let endless = demand(None);
    assert_eq!(endless.awaited(at(0), at(1_000_000)), Some(awaited(None)));
}

#[test]
fn a_wait_ends_with_its_last_deadline_and_first_changes_at_its_earliest() {
    let bounded = [awaited(Some(130)), awaited(Some(110))];
    assert_eq!(wait_ends(&bounded), Some(at(130)));
    assert_eq!(next_expiry(&bounded), Some(at(110)));

    let mixed = [awaited(None), awaited(Some(110))];
    assert_eq!(wait_ends(&mixed), None);
    assert_eq!(next_expiry(&mixed), Some(at(110)));

    assert_eq!(wait_ends(&[]), None);
    assert_eq!(next_expiry(&[]), None);
}
