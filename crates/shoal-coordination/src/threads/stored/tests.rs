use super::*;

/// A thread's record of each kind, one with each optional field present.
pub(super) fn records() -> Vec<StoredThread> {
    let bare = |kind| StoredThread {
        kind,
        name: "Which database?".into(),
        created_at: UnixTime::from_seconds(1_795_721_037),
        holder_name: None,
        holder_number: None,
        opener_name: None,
        opener_number: None,
        resolver_id: None,
    };
    vec![
        bare(ThreadKind::Question),
        bare(ThreadKind::Request),
        StoredThread {
            holder_name: Some(SpaceName::from("worker")),
            holder_number: Some(SpaceNumber::new(3)),
            opener_name: Some(SpaceName::from("lead")),
            opener_number: Some(SpaceNumber::new(2)),
            resolver_id: Some(SpaceId::from("work")),
            ..bare(ThreadKind::Review)
        },
    ]
}
