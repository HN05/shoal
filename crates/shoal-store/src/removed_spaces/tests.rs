use super::*;

/// Removed spaces of a repository and of none.
pub(super) fn rows() -> Vec<RemovedSpaceRow> {
    vec![
        RemovedSpaceRow {
            space_id: SpaceId::from("work"),
            sequence: 1,
            repository_id: Some(RepositoryId::from("repo")),
            expires_at: UnixTime::from_seconds(60),
        },
        RemovedSpaceRow {
            space_id: SpaceId::from("chat"),
            sequence: 2,
            repository_id: None,
            expires_at: UnixTime::from_seconds(60),
        },
    ]
}

pub(super) fn completed() -> Vec<CompletedRemoval> {
    vec![CompletedRemoval {
        space_id: SpaceId::from("work"),
    }]
}
