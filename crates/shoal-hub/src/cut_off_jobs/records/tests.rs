use super::*;

pub(super) fn jobs() -> Vec<StoredJob> {
    vec![StoredJob {
        name: "rust".to_owned(),
        cut_off_by: "the machine going to sleep".to_owned(),
        stopped_at: UnixTime::from_seconds(1_700_000_000),
    }]
}
