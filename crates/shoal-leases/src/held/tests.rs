use anyhow::Result;
use shoal_protocol::acquirers::Acquirer;
use shoal_protocol::containers::{ContainerProject, ContainerRuntime};
use shoal_store::test_support::queries::populated_database_with;

use super::*;
use crate::containers::records::{Recorded, record_released, record_starting};

/// The Compose project of the workspace `id`, starting.
fn project(id: &SpaceId) -> Recorded {
    Recorded {
        project: ContainerProject {
            workspace_id: id.clone(),
            project: format!("shoal-{id}"),
            runtime: ContainerRuntime::Docker,
            compose: "compose.yaml".into(),
            state: ContainerState::Starting,
            acquirer: Acquirer::User,
            reason: None,
            error: None,
        },
        for_agent: false,
    }
}

#[test]
fn each_space_is_kept_by_its_own_leases_and_containers_that_may_run() -> Result<()> {
    let mut db = populated_database_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db)?;
    let [leasing, starting, released] = ["owner-0", "owner-1", "owner-2"].map(SpaceId::from);
    db.execute(
        "DELETE FROM resource_leases WHERE workspace_id<>?1",
        [&leasing],
    )?;
    record_starting(db, &project(&starting))?;
    record_starting(db, &project(&released))?;
    let mut stopped = project(&released);
    stopped.project.state = ContainerState::Stopped;
    record_released(db, &stopped)?;
    let held = held_among(db, &Among::new([&leasing, &starting, &released]))?;
    let of = |id: &SpaceId| held.get(id).copied().unwrap_or_default();
    let permits = HeldLeases {
        permits: true,
        ..HeldLeases::default()
    };
    let containers = HeldLeases {
        containers: true,
        ..HeldLeases::default()
    };
    assert_eq!(of(&leasing), permits);
    assert_eq!(of(&starting), containers);
    assert_eq!(of(&released), HeldLeases::default());
    Ok(())
}
