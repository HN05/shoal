use anyhow::Result;
use shoal_protocol::acquirers::Acquirer;
use shoal_protocol::containers::{ContainerProject, ContainerRuntime, ContainerState};
use shoal_protocol::resources::{Definition, LockMode, ResourceLease, Scope};
use shoal_store::test_support::{migrated_with, seeds, write_with};

use super::*;
use crate::containers::records::{Recorded, record_starting, record_stopped, record_stopping};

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

/// The user's lease `name` of the pool `pool` in the workspace `id`.
fn lease(id: &SpaceId, name: &str) -> ResourceLease {
    ResourceLease {
        repository: None,
        mode: LockMode::Permit,
        id: format!("{id}-{name}"),
        workspace_id: id.clone(),
        scope: Scope::Global,
        pool: "pool".into(),
        name: name.into(),
        resource: "pool".into(),
        reason: None,
        created_at: shoal_protocol::time::UnixTime::from_seconds(0),
        acquirer: Acquirer::User,
    }
}

#[test]
fn each_space_is_kept_by_its_own_leases_and_containers_that_may_run() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let [leasing, starting, stopping, released, other] =
        ["leasing", "starting", "stopping", "released", "other"].map(SpaceId::from);
    for id in [&leasing, &starting, &stopping, &released, &other] {
        seeds::ready_workspace(&db, "repo", id.as_str(), id.as_str())?;
    }
    let db = &write_with(&mut db, crate::migrations::TESTED)?;
    let definition = Definition {
        capacity: 2,
        reason: None,
        resources: Default::default(),
    };
    for id in [&leasing, &other] {
        crate::resources::record_granted(db, &lease(id, "default"), &definition)?;
    }
    record_starting(db, &project(&starting))?;
    record_starting(db, &project(&stopping))?;
    record_stopping(db, &project(&stopping))?;
    record_starting(db, &project(&released))?;
    record_stopping(db, &project(&released))?;
    record_stopped(db, &project(&released))?;
    let among = Among::new([&leasing, &starting, &stopping, &released]);
    let held = held_among(&db.state(), &among);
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
    // A stop a restart cut off may have left services running.
    assert_eq!(of(&stopping), containers);
    assert_eq!(of(&released), HeldLeases::default());
    assert!(!held.contains_key(&other), "{held:?}");
    Ok(())
}
