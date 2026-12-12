use anyhow::Result;
use shoal_protocol::acquirers::Acquirer;
use shoal_protocol::resources::{Definition, LockMode, ResourceLease, Scope};
use shoal_store::test_support::{migrated_with, seeds, write_with};

use super::*;
use crate::model::PortReservation;

/// The user's permit of a global pool in the space `id`.
fn permit(id: &SpaceId) -> ResourceLease {
    ResourceLease {
        repository: None,
        mode: LockMode::Permit,
        id: format!("{id}-permit"),
        workspace_id: id.clone(),
        scope: Scope::Global,
        pool: "pool".into(),
        name: "default".into(),
        resource: "pool".into(),
        reason: None,
        created_at: shoal_protocol::time::UnixTime::from_seconds(0),
        acquirer: Acquirer::User,
    }
}

/// The port `port` that the space `id` reserved as `web`.
fn port(id: &SpaceId, port: u16) -> PortReservation {
    PortReservation {
        workspace_id: id.clone(),
        name: "web".into(),
        port,
        env_var: "SHOAL_PORT_WEB".into(),
        reason: None,
    }
}

#[test]
fn a_space_releases_its_ports_and_permits_with_its_worktree() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let [leaving, other] = ["leaving", "other"].map(SpaceId::from);
    let db = &write_with(&mut db, crate::migrations::TESTED)?;
    let definition = Definition {
        capacity: 2,
        reason: None,
        resources: Default::default(),
    };
    for (id, number) in [(&leaving, 4000), (&other, 4001)] {
        seeds::ready_workspace(db, "repo", id.as_str(), id.as_str())?;
        crate::resources::record_granted(db, &permit(id), &definition)?;
        ports::records::put(db, port(id, number));
    }
    release_with_worktree(db, &leaving);
    let state = db.state();
    let permits = |id: &SpaceId| -> Vec<String> {
        (resources::leases(&state, Some(id)).into_iter())
            .map(|lease| lease.id)
            .collect()
    };
    let ports = |id: &SpaceId| -> Vec<u16> {
        (ports::records::ports(&state, Some(id)).into_iter())
            .map(|port| port.port)
            .collect()
    };
    assert_eq!((permits(&leaving), ports(&leaving)), (vec![], vec![]));
    assert_eq!(
        (permits(&other), ports(&other)),
        (vec!["other-permit".to_owned()], vec![4001])
    );
    Ok(())
}
