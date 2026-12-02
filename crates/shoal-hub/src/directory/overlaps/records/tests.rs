use super::*;

pub(super) fn attempts() -> Vec<Attempt> {
    vec![Attempt {
        attempt: 2,
        attempted_at: UnixTime::from_seconds(1_700_000_000),
    }]
}
