use shoal_protocol::test_support;

use super::*;

/// Queued runs' launches as their rows keep them, which take every part of
/// their shape.
pub(super) fn waiting() -> Vec<Waiting> {
    let keys = [Some("issue-12".to_owned()), None].into_iter().cycle();
    (test_support::launches().into_iter().zip(keys))
        .map(|(launch, key)| Waiting { launch, key })
        .collect()
}

pub(super) fn states() -> Vec<StoredState> {
    vec![
        StoredState {
            created_at: UnixTime::from_seconds(1_700_000_000),
            counted_from: UnixTime::from_seconds(1_700_000_600),
            last_fired_at: Some(UnixTime::from_seconds(1_700_000_300)),
        },
        StoredState {
            created_at: UnixTime::from_seconds(1_700_000_000),
            counted_from: UnixTime::from_seconds(1_700_000_000),
            last_fired_at: None,
        },
    ]
}

pub(super) fn runs() -> Vec<StoredRun> {
    vec![
        StoredRun {
            at: UnixTime::from_seconds(1_700_000_000),
            reason: None,
            space_id: Some(SpaceId::from("space-1")),
            queue_entry: None,
            issue: Some("https://forge.example/team/repo/issues/12".parse().unwrap()),
        },
        StoredRun {
            at: UnixTime::from_seconds(1_700_000_100),
            reason: None,
            space_id: None,
            queue_entry: Some(QueueEntryId::from("entry-1")),
            issue: None,
        },
        StoredRun {
            at: UnixTime::from_seconds(1_700_000_200),
            reason: Some("a run of the trigger still works".to_owned()),
            space_id: None,
            queue_entry: None,
            issue: None,
        },
    ]
}

pub(super) fn keys() -> Vec<StoredKey> {
    vec![StoredKey {
        expires_at: UnixTime::from_seconds(1_700_003_600),
    }]
}

pub(super) fn subjects() -> Vec<StoredSubject> {
    vec![StoredSubject {
        space_id: SpaceId::from("space-1"),
    }]
}
