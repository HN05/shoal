use super::*;

pub(super) fn holds() -> Vec<StoredHold> {
    vec![
        StoredHold {
            reason: None,
            created_at: UnixTime::from_seconds(1),
        },
        StoredHold {
            reason: Some("Keep the logs".to_owned()),
            created_at: UnixTime::from_seconds(2),
        },
    ]
}
