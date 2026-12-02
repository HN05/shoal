use super::*;

pub(super) fn jobs() -> Vec<StoredJob> {
    vec![
        StoredJob {
            name: "rust".to_owned(),
            stopped_at: UnixTime::from_seconds(1_700_000_000),
            cut_off_by: Some("the machine going to sleep".to_owned()),
        },
        StoredJob {
            name: "lint".to_owned(),
            stopped_at: UnixTime::from_seconds(1_700_000_100),
            cut_off_by: None,
        },
    ]
}
