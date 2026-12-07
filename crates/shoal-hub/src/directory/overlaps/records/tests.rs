use super::*;

pub(super) fn overlaps() -> Vec<StoredOverlap> {
    let overlap = |second: &str, told| StoredOverlap {
        url: "https://forge.example/team/repo/issues/4".to_owned(),
        first_id: "space-a".into(),
        second_id: second.into(),
        told,
        attempt: Attempt {
            attempt: 2,
            attempted_at: UnixTime::from_seconds(1_700_000_000),
            found_at: UnixTime::from_seconds(1_700_000_000),
        },
    };
    vec![overlap("space-b", false), overlap("space-c", true)]
}

pub(super) fn deliveries() -> Vec<Delivered> {
    vec![Delivered {
        url: "https://forge.example/team/repo/issues/4".to_owned(),
        first_id: "space-a".into(),
        second_id: "space-b".into(),
        recipient: "laptop".to_owned(),
    }]
}

#[test]
fn a_delivery_claims_the_next_attempt_only_of_the_attempt_it_reserved() {
    let reserved = Attempt {
        attempt: 2,
        attempted_at: UnixTime::from_seconds(1),
        found_at: UnixTime::from_seconds(0),
    };
    let begun = UnixTime::from_seconds(9);
    let next = Attempt {
        attempt: 3,
        attempted_at: begun,
        found_at: UnixTime::from_seconds(0),
    };
    assert_eq!(reserved.claimed(2, begun), Some(next));
    assert_eq!(reserved.claimed(1, begun), None);
}

#[test]
fn a_pair_is_stale_once_its_attempt_began_before_the_cutoff() {
    let begun = |pair: &'static str, at: i64| {
        let attempt = Attempt {
            attempt: 1,
            attempted_at: UnixTime::from_seconds(at),
            found_at: UnixTime::from_seconds(0),
        };
        (pair, attempt)
    };
    let pending = vec![begun("old", 4), begun("now", 5), begun("new", 6)];
    assert_eq!(begun_before(pending, UnixTime::from_seconds(5)), ["old"]);
}
