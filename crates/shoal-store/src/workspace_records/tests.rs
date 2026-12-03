use super::*;

pub(super) fn workspaces() -> Vec<StoredWorkspace> {
    vec![
        StoredWorkspace::default(),
        StoredWorkspace {
            error: Some("setup failed".to_owned()),
            observed_branch: Some(BranchName::from("topic-1")),
            lifecycle_generation: 3,
            active_at: Some(UnixTime::from_seconds(5)),
            copy: Some(StoredCopy {
                from: SpaceId::from("source"),
                checkpoint: Some(CheckpointNumber::new(2)),
                starting_checkpoint: CheckpointNumber::new(1),
                index: "c".repeat(40),
            }),
            removal_directory: None,
        },
        StoredWorkspace {
            error: None,
            observed_branch: Some(BranchName::from("topic-2")),
            lifecycle_generation: 0,
            active_at: None,
            copy: Some(StoredCopy {
                from: SpaceId::from("source"),
                checkpoint: None,
                starting_checkpoint: CheckpointNumber::new(3),
                index: String::new(),
            }),
            removal_directory: None,
        },
        StoredWorkspace {
            removal_directory: Some("1:2".to_owned()),
            ..StoredWorkspace::default()
        },
    ]
}
