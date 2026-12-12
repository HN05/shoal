use serde_json::json;

use super::*;

#[test]
fn a_summary_round_trips_with_its_id_and_number_out_of_its_json() {
    let summary = json!({
        "id": "work",
        "number": 7,
        "name": "work",
        "parent": shoal_ids::space_ids::SpaceId::ROOT, "status": "working",
        "agent": true,
    });
    let space: SpaceSummary = serde_json::from_value(summary.clone()).unwrap();
    let stored = Stored::of(&space).unwrap();
    assert_eq!(stored.number, 7);
    let kept = serde_json::to_value(&stored.summary).unwrap();
    assert_eq!(
        (kept["message"].get(ID), kept["message"].get(NUMBER)),
        (None, None)
    );
    let read = stored.summary(&space.id).unwrap();
    assert_eq!(serde_json::to_value(read).unwrap(), summary);
}

/// A summary as `release` kept it, none for one before releases were
/// recorded.
fn summary(release: Option<&str>) -> Kept {
    kept_messages::kept_by(release, &json!({"name": "repo"}))
}

pub(super) fn listings() -> Vec<StoredListing> {
    let listing = |space: &str, release| StoredListing {
        space_id: SpaceId::from(space.to_owned()),
        member_id: MemberId::from("laptop".to_owned()),
        number: SpaceNumber::new(3),
        summary: summary(release),
        reported_at: UnixTime::from_seconds(1),
    };
    vec![listing("space-0", Some("0.26.1")), listing("space-1", None)]
}

pub(super) fn copies() -> Vec<StoredCopy> {
    let copy = |space: &str, release, handed_over| StoredCopy {
        space_id: SpaceId::from(space.to_owned()),
        member_id: MemberId::from("laptop".to_owned()),
        number: SpaceNumber::new(3),
        summary: summary(release),
        since: UnixTime::from_seconds(1),
        handed_over,
    };
    vec![
        copy("space-0", Some("0.26.1"), false),
        copy("space-1", None, true),
    ]
}
