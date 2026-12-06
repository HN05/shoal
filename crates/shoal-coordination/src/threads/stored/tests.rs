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
        reviewer: false,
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
        StoredThread {
            reviewer: true,
            ..bare(ThreadKind::Review)
        },
    ]
}

/// A post's record with each optional field present, and one without.
pub(super) fn posts() -> Vec<StoredPost> {
    let bare = StoredPost {
        created_at: UnixTime::from_seconds(1_795_721_037),
        text: "Postgres?".into(),
        sender_name: None,
        sender_number: None,
        forwarded_to: None,
        forwarded_name: None,
        forwarded_number: None,
        alert_seq: None,
    };
    vec![
        StoredPost {
            sender_name: Some(SpaceName::from("worker")),
            sender_number: Some(SpaceNumber::new(3)),
            forwarded_to: Some(SpaceId::from("lead")),
            forwarded_name: Some(SpaceName::from("lead")),
            forwarded_number: Some(SpaceNumber::new(2)),
            alert_seq: Some(7),
            ..bare.clone()
        },
        bare,
    ]
}
