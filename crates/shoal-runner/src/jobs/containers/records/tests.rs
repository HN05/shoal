use super::*;

pub(super) fn jobs() -> Vec<StoredContainerJob> {
    vec![
        StoredContainerJob {
            workspace_id: SpaceId::from("ci-0".to_owned()),
            runtime: ContainerRuntime::Docker,
            removal: None,
        },
        StoredContainerJob {
            workspace_id: SpaceId::from("ci-1".to_owned()),
            runtime: ContainerRuntime::Podman,
            removal: Some(StoredRemoval {
                containers: vec!["c0ffee".to_owned()],
                volumes: vec!["TASK-1".to_owned(), "TASK-1-env".to_owned()],
                networks: vec!["TASK-1-network".to_owned()],
            }),
        },
    ]
}
