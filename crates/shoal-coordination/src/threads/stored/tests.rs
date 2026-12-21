use serde_json::json;

use super::*;

pub(super) fn records() -> Vec<StoredThread> {
    let bare = |id, kind| StoredThread {
        id,
        space_id: SpaceId::from("work"),
        kind,
        name: "Which database?".into(),
        created_at: UnixTime::from_seconds(1_795_721_037),
        opener: Sender::Shoal,
        opener_id: None,
        opener_name: None,
        opener_number: None,
        holder_id: SpaceId::root(),
        holder_name: None,
        holder_number: None,
        held: false,
        severity: None,
        review_id: None,
        resolution: None,
        reviewer: false,
    };
    let details: Vec<Details> = serde_json::from_value(json!([
        {"reason": "the caller checks"},
        {"issue": "#12"},
        {"of": {"space_number": 3, "item": 2, "number": "3.2"}},
        {"cause": "completion"},
    ]))
    .unwrap();
    let outcomes = [
        OutcomeKind::WontFix,
        OutcomeKind::Deferred,
        OutcomeKind::Duplicate,
        OutcomeKind::Closed,
    ];
    let resolved =
        (outcomes.into_iter().zip(details).zip(4..)).map(|((outcome, details), id)| StoredThread {
            resolution: Some(StoredResolution {
                outcome,
                details,
                by: Sender::Space,
                resolver_id: Some(SpaceId::from("work")),
                resolved_at: UnixTime::from_seconds(1_795_721_100),
            }),
            ..bare(id, ThreadKind::Question)
        });
    let more: Vec<StoredThread> = [
        (
            8,
            OutcomeKind::Answered,
            json!({}),
            Sender::User,
            Some(SpaceId::root()),
            Some(Severity::Blocker),
        ),
        (
            9,
            OutcomeKind::Done,
            json!({}),
            Sender::Space,
            Some(SpaceId::from("work")),
            Some(Severity::Nit),
        ),
        (
            10,
            OutcomeKind::FalsePositive,
            json!({"reason": "the caller checks"}),
            Sender::Space,
            Some(SpaceId::from("work")),
            None,
        ),
        (
            11,
            OutcomeKind::Withdrawn,
            json!({}),
            Sender::Shoal,
            None,
            None,
        ),
        (
            12,
            OutcomeKind::Closed,
            json!({"cause": "removal"}),
            Sender::Shoal,
            Some(SpaceId::from("work")),
            None,
        ),
    ]
    .into_iter()
    .map(
        |(id, outcome, details, by, resolver_id, severity)| StoredThread {
            severity,
            resolution: Some(StoredResolution {
                outcome,
                details: serde_json::from_value(details).unwrap(),
                by,
                resolver_id,
                resolved_at: UnixTime::from_seconds(1_795_721_100),
            }),
            ..bare(id, ThreadKind::Question)
        },
    )
    .collect();
    [
        bare(1, ThreadKind::Question),
        bare(2, ThreadKind::Request),
        StoredThread {
            opener: Sender::Space,
            opener_id: Some(SpaceId::from("lead")),
            opener_name: Some(SpaceName::from("lead")),
            opener_number: Some(SpaceNumber::new(2)),
            holder_id: SpaceId::from("work"),
            holder_name: Some(SpaceName::from("worker")),
            holder_number: Some(SpaceNumber::new(3)),
            held: true,
            severity: Some(Severity::ShouldFix),
            review_id: Some(ReviewId(7)),
            resolution: Some(StoredResolution {
                outcome: OutcomeKind::Fixed,
                details: Details::default(),
                by: Sender::User,
                resolver_id: Some(SpaceId::root()),
                resolved_at: UnixTime::from_seconds(1_795_721_100),
            }),
            ..bare(3, ThreadKind::Review)
        },
        StoredThread {
            opener: Sender::Space,
            opener_id: Some(SpaceId::from("reviewer")),
            holder_id: SpaceId::from("work"),
            severity: Some(Severity::Nit),
            reviewer: true,
            ..bare(13, ThreadKind::Review)
        },
        StoredThread {
            opener: Sender::User,
            holder_id: SpaceId::from("work"),
            review_id: Some(ReviewId(7)),
            resolution: Some(StoredResolution {
                outcome: OutcomeKind::Dismissed,
                details: serde_json::from_value(json!({"login": "ann"})).unwrap(),
                by: Sender::User,
                resolver_id: None,
                resolved_at: UnixTime::from_seconds(1_795_721_100),
            }),
            ..bare(14, ThreadKind::Review)
        },
    ]
    .into_iter()
    .chain(resolved)
    .chain(more)
    .collect()
}

pub(super) fn posts() -> Vec<StoredPost> {
    let bare = |id| StoredPost {
        id,
        thread_id: 1,
        number: u32::try_from(id).unwrap(),
        created_at: UnixTime::from_seconds(1_795_721_037),
        amended_at: None,
        side: None,
        sender: Sender::Shoal,
        sender_id: None,
        sender_name: None,
        sender_number: None,
        text: "Postgres?".into(),
        mentions: Vec::new(),
        ui: None,
        answer: None,
        in_chat: false,
        forwards: false,
        forwarded_to: None,
        invited: Vec::new(),
        reactions: Vec::new(),
        forwarded_name: None,
        forwarded_number: None,
        alert_id: None,
        alert_seq: None,
    };
    let answers: Vec<StoredAnswer> = serde_json::from_value(json!([
        {"post": 4, "action": "pick", "values": {"database": "sqlite"}},
        {"action": "choice-1"},
    ]))
    .unwrap();
    let mut answers = answers.into_iter();
    vec![
        StoredPost {
            side: Some(Side::Opener),
            sender: Sender::Space,
            sender_id: Some(SpaceId::from("work")),
            sender_name: Some(SpaceName::from("worker")),
            sender_number: Some(SpaceNumber::new(3)),
            in_chat: true,
            forwards: true,
            forwarded_to: Some(SpaceId::from("lead")),
            forwarded_name: Some(SpaceName::from("lead")),
            forwarded_number: Some(SpaceNumber::new(2)),
            alert_id: Some(5),
            alert_seq: Some(7),
            mentions: shoal_protocol::test_support::references::mentions(),
            ..bare(1)
        },
        StoredPost {
            side: Some(Side::Holder),
            ui: Some(json!({
                "version": "v1.0",
                "createSurface": {
                    "surfaceId": "choice",
                    "catalogId": "https://a2ui.org/specification/v1_0/basic_catalog.json",
                    "components": [{"id": "root", "component": "Text", "text": "Which database?"}],
                },
            })),
            ..bare(2)
        },
        StoredPost {
            side: Some(Side::Opener),
            sender: Sender::User,
            sender_id: Some(SpaceId::root()),
            answer: answers.next(),
            ..bare(3)
        },
        StoredPost {
            answer: answers.next(),
            ..bare(4)
        },
        bare(5),
        StoredPost {
            side: None,
            sender: Sender::Space,
            sender_id: Some(SpaceId::from("lead")),
            invited: vec![
                StoredParty {
                    id: SpaceId::from("side"),
                    name: Some(SpaceName::from("side")),
                    number: Some(SpaceNumber::new(4)),
                },
                StoredParty {
                    id: SpaceId::root(),
                    name: None,
                    number: None,
                },
            ],
            ..bare(6)
        },
        StoredPost {
            amended_at: Some(UnixTime::from_seconds(1_795_721_100)),
            ..bare(7)
        },
        StoredPost {
            reactions: (ReactionName::ALL.iter().enumerate())
                .map(|(index, reaction)| StoredReaction {
                    reaction: *reaction,
                    by: match index % 2 {
                        0 => StoredParty {
                            id: SpaceId::from("work"),
                            name: Some(SpaceName::from("worker")),
                            number: Some(SpaceNumber::new(3)),
                        },
                        _ => StoredParty {
                            id: SpaceId::root(),
                            name: None,
                            number: None,
                        },
                    },
                })
                .collect(),
            ..bare(8)
        },
    ]
}
