use super::*;

pub(super) fn attempts() -> Vec<Attempt> {
    vec![Attempt {
        attempt: 2,
        attempted_at: UnixTime::from_seconds(1_700_000_000),
    }]
}

#[test]
fn a_delivery_claims_the_next_attempt_only_of_the_attempt_it_reserved() {
    let reserved = Attempt {
        attempt: 2,
        attempted_at: UnixTime::from_seconds(1),
    };
    let begun = UnixTime::from_seconds(9);
    let next = Attempt {
        attempt: 3,
        attempted_at: begun,
    };
    assert_eq!(reserved.claimed(2, begun), Some(next));
    assert_eq!(reserved.claimed(1, begun), None);
}
