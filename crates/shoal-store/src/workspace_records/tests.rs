use super::*;

pub(super) fn workspaces() -> Vec<StoredWorkspace> {
    vec![
        StoredWorkspace::default(),
        StoredWorkspace {
            active_at: Some(UnixTime::from_seconds(5)),
            copy: Some(StoredCopy {
                from: SpaceId::from("source"),
                checkpoint: Some(CheckpointNumber::new(2)),
                starting_checkpoint: CheckpointNumber::new(1),
                index: "c".repeat(40),
            }),
        },
        StoredWorkspace {
            active_at: None,
            copy: Some(StoredCopy {
                from: SpaceId::from("source"),
                checkpoint: None,
                starting_checkpoint: CheckpointNumber::new(3),
                index: String::new(),
            }),
        },
    ]
}
