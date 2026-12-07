use super::*;

/// Holds as their records keep them, one each placer's.
pub(super) fn holds() -> Vec<StoredHold> {
    vec![
        StoredHold {
            space_id: SpaceId::from("space-0"),
            name: "a".to_owned(),
            placed_by: HoldPlacer::User,
            reason: None,
            created_at: UnixTime::from_seconds(1),
        },
        StoredHold {
            space_id: SpaceId::from("space-0"),
            name: "b".to_owned(),
            placed_by: HoldPlacer::Agent,
            reason: Some("Keep the logs".to_owned()),
            created_at: UnixTime::from_seconds(2),
        },
    ]
}
