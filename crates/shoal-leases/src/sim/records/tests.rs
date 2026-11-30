use super::*;
use crate::store::Store;
use serde_json::{Value, json};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::sim::SimulatorState;
use shoal_store::test_support::open_database;

fn record(id: &str, current: Option<&str>, last: Option<&str>) -> Simulator {
    Simulator {
        id: id.into(),
        udid: None,
        device: "phone".into(),
        runtime: "ios".into(),
        workspace_id: current.map(SpaceId::from),
        last_workspace_id: last.map(SpaceId::from),
        lease_name: Some("default".into()),
        reason: None,
        state: SimulatorState::Booting,
        last_used: UnixTime::from_seconds(42),
        error: None,
        installed_apps: None,
        acquirer: Acquirer::User,
    }
}

fn ids(db: &Connection, owner: Option<&SpaceId>) -> Result<Vec<String>> {
    Ok(list(db, owner)?.into_iter().map(|sim| sim.id).collect())
}

#[tokio::test]
async fn transitions_and_reopens_keep_ownership() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("state.db");
    let store = Store::open(path.clone()).await?;
    let mut connection = open_database(&path)?;
    let before = shoal_store::test_support::write(&mut connection)?;
    let db = &before;
    let mut sim = record("b", Some("A"), None);
    insert(db, &sim)?;
    insert(db, &record("a", None, Some("A")))?;
    insert(db, &record("c", None, None))?;
    assert_eq!(ids(db, Some(&SpaceId::from("A")))?, ["a", "b"]);
    assert_eq!(ids(db, None)?, ["a", "b", "c"]);
    sim.state = SimulatorState::Leased;
    record_boot(db, &sim)?;
    assert_eq!(ids(db, Some(&SpaceId::from("A")))?, ["a", "b"]);
    sim.workspace_id = None;
    sim.last_workspace_id = Some("A".into());
    assert!(record_released(db, &sim)?);
    assert_eq!(ids(db, Some(&SpaceId::from("A")))?, ["a", "b"]);

    // The persisted claim changes owner before boot updates the previous owner.
    sim.workspace_id = Some("B".into());
    sim.state = SimulatorState::Booting;
    record_claimed(db, &sim)?;
    assert_eq!(ids(db, Some(&SpaceId::from("A")))?, ["a"]);
    assert_eq!(ids(db, Some(&SpaceId::from("B")))?, ["b"]);
    // The reopened store migrates what the claim committed.
    before.commit()?;
    drop(store);
    drop(Store::open(path).await?);
    let db = &shoal_store::test_support::write(&mut connection)?;
    assert_eq!(ids(db, Some(&SpaceId::from("B")))?, ["b"]);
    sim.last_workspace_id = Some("B".into());
    sim.state = SimulatorState::Failed;
    record_boot(db, &sim)?;
    assert_eq!(ids(db, Some(&SpaceId::from("A")))?, ["a"]);
    assert_eq!(ids(db, Some(&SpaceId::from("B")))?, ["b"]);
    delete(db, "b")?;
    assert!(ids(db, Some(&SpaceId::from("B")))?.is_empty());
    Ok(())
}

/// The simulator `id` as the store holds it.
fn stored(db: &Connection, id: &str) -> Result<Option<Simulator>> {
    Ok(list(db, None)?.into_iter().find(|sim| sim.id == id))
}

/// The simulator `sim` as another path left it: in `state`, held by the
/// workspace `owner`.
fn moved_to(db: &Write<'_>, sim: &Simulator, state: SimulatorState, owner: Option<&str>) {
    let mut moved = sim.clone();
    (moved.state, moved.workspace_id) = (state, owner.map(SpaceId::from));
    delete(db, &sim.id).unwrap();
    insert(db, &moved).unwrap();
}

fn failure(result: Result<impl std::fmt::Debug>) -> String {
    format!("{:#}", result.unwrap_err())
}

#[test]
fn a_release_leaves_a_lease_another_release_left_idle() -> Result<()> {
    let mut db = shoal_store::test_support::migrated()?;
    let db = &shoal_store::test_support::write(&mut db)?;
    let mut sim = record("sim", Some("A"), None);
    sim.state = SimulatorState::Leased;
    insert(db, &sim)?;
    moved_to(db, &sim, SimulatorState::Idle, None);
    (sim.workspace_id, sim.installed_apps) = (None, Some(4));

    assert!(!record_released(db, &sim)?);
    assert_eq!(stored(db, "sim")?.unwrap().installed_apps, None);
    delete(db, "sim")?;
    assert!(!record_released(db, &sim)?);
    assert!(stored(db, "sim")?.is_none());
    Ok(())
}

#[test]
fn a_release_refuses_a_device_claimed_since_it_was_read() -> Result<()> {
    let mut db = shoal_store::test_support::migrated()?;
    let db = &shoal_store::test_support::write(&mut db)?;
    let mut sim = record("sim", Some("A"), None);
    sim.state = SimulatorState::Leased;
    insert(db, &sim)?;
    moved_to(db, &sim, SimulatorState::Booting, Some("B"));
    sim.workspace_id = None;

    let refused = failure(record_released(db, &sim));
    assert!(refused.contains("became booting"), "{refused}");
    let held = stored(db, "sim")?.unwrap();
    assert_eq!(held.workspace_id, Some(SpaceId::from("B")));
    Ok(())
}

#[test]
fn a_claim_refuses_a_device_another_claim_took() -> Result<()> {
    let mut db = shoal_store::test_support::migrated()?;
    let db = &shoal_store::test_support::write(&mut db)?;
    let mut sim = record("sim", None, Some("A"));
    sim.state = SimulatorState::Idle;
    insert(db, &sim)?;
    moved_to(db, &sim, SimulatorState::Booting, Some("B"));
    (sim.state, sim.workspace_id) = (SimulatorState::Booting, Some("C".into()));

    let refused = failure(record_claimed(db, &sim));
    assert!(refused.contains("is booting"), "{refused}");
    let held = stored(db, "sim")?.unwrap();
    assert_eq!(held.workspace_id, Some(SpaceId::from("B")));
    delete(db, "sim")?;
    let refused = failure(record_claimed(db, &sim));
    assert!(refused.contains("was deleted"), "{refused}");
    assert!(stored(db, "sim")?.is_none());
    Ok(())
}

#[test]
fn a_boot_refuses_a_device_that_moved_or_went_while_it_booted() -> Result<()> {
    let mut db = shoal_store::test_support::migrated()?;
    let db = &shoal_store::test_support::write(&mut db)?;
    let mut sim = record("sim", Some("A"), None);
    insert(db, &sim)?;
    moved_to(db, &sim, SimulatorState::Failed, Some("A"));
    sim.state = SimulatorState::Leased;

    let refused = failure(record_boot(db, &sim));
    assert!(refused.contains("became failed"), "{refused}");
    assert_eq!(stored(db, "sim")?.unwrap().state, SimulatorState::Failed);
    delete(db, "sim")?;
    let refused = failure(record_boot(db, &sim));
    assert!(refused.contains("was deleted"), "{refused}");
    assert!(stored(db, "sim")?.is_none());
    Ok(())
}

#[test]
fn a_found_device_is_recorded_only_on_the_simulator_as_read() -> Result<()> {
    let mut db = shoal_store::test_support::migrated()?;
    let db = &shoal_store::test_support::write(&mut db)?;
    let mut sim = record("sim", Some("A"), None);
    insert(db, &sim)?;
    moved_to(db, &sim, SimulatorState::Leased, Some("A"));
    sim.udid = Some("U".into());

    let refused = failure(record_found_device(db, &sim));
    assert!(refused.contains("became leased"), "{refused}");
    assert_eq!(stored(db, "sim")?.unwrap().udid, None);
    // A deleted simulator stays deleted.
    delete(db, "sim")?;
    record_found_device(db, &sim)?;
    assert!(stored(db, "sim")?.is_none());
    Ok(())
}

#[test]
fn a_holder_is_recorded_only_while_the_lease_stays() -> Result<()> {
    let mut db = shoal_store::test_support::migrated()?;
    let db = &shoal_store::test_support::write(&mut db)?;
    let mut sim = record("sim", Some("A"), None);
    sim.state = SimulatorState::Leased;
    insert(db, &sim)?;
    let agent = Acquirer::Agent {
        space_id: SpaceId::from("A"),
    };
    sim.acquirer = agent.clone();
    assert!(record_holder(db, &sim)?);
    assert_eq!(stored(db, "sim")?.unwrap().acquirer, agent);

    moved_to(db, &sim, SimulatorState::Idle, None);
    sim.acquirer = Acquirer::User;
    assert!(!record_holder(db, &sim)?);
    assert_eq!(stored(db, "sim")?.unwrap().workspace_id, None);
    delete(db, "sim")?;
    assert!(!record_holder(db, &sim)?);
    assert!(stored(db, "sim")?.is_none());

    sim.state = SimulatorState::Booting;
    insert(db, &sim)?;
    moved_to(db, &sim, SimulatorState::Failed, Some("A"));
    let refused = failure(record_holder(db, &sim));
    assert!(refused.contains("became failed"), "{refused}");
    Ok(())
}

#[test]
fn a_simulator_round_trips_through_its_columns_and_record() -> Result<()> {
    let mut db = shoal_store::test_support::migrated()?;
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    let mut sim = record("sim", Some("A"), Some("B"));
    (sim.udid, sim.reason, sim.error) = (Some("U".into()), Some("why".into()), Some("e".into()));
    (sim.state, sim.installed_apps) = (SimulatorState::Leased, Some(3));
    insert(db, &sim)?;

    let [saved] = &list(db, None)?[..] else {
        anyhow::bail!("expected one simulator");
    };
    assert_eq!(serde_json::to_value(saved)?, serde_json::to_value(&sim)?);
    let (state, current, last, record): (String, String, String, String) = db.query_row(
        "SELECT state,workspace_id,last_workspace_id,record FROM simulators",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    assert_eq!((&*state, &*current, &*last), ("leased", "A", "B"));
    let record: Value = serde_json::from_str(&record)?;
    for moved in ["id", "state", "workspace_id", "last_workspace_id"] {
        assert_eq!(record.get(moved), None, "{record}");
    }
    Ok(())
}

#[test]
fn a_row_that_does_not_decode_names_its_simulator() -> Result<()> {
    let mut db = shoal_store::test_support::migrated()?;
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    insert(db, &record("owned", Some("A"), None))?;
    let fields = json!({"udid": null, "device": "phone", "runtime": "ios", "lease_name": null,
        "reason": null, "last_used": 42, "error": null, "installed_apps": null,
        "acquirer": {"kind": "user"}});
    let broken = |state: &str, record: &Value| {
        db.execute("DELETE FROM simulators WHERE id='broken'", [])?;
        db.execute(
            "INSERT INTO simulators(id,state,workspace_id,record) VALUES ('broken',?1,'B',?2)",
            [state, &record.to_string()],
        )
    };
    broken("unknown-state", &fields)?;
    assert_eq!(ids(db, Some(&SpaceId::from("A")))?, ["owned"]);
    for owner in [None, Some(SpaceId::from("B"))] {
        let diagnostic = format!("{:#}", list(db, owner.as_ref()).unwrap_err());
        assert!(
            diagnostic.contains("decode simulator broken"),
            "{diagnostic}"
        );
        assert!(diagnostic.contains("unknown-state"), "{diagnostic}");
    }

    // A record that still holds a field its columns hold is refused.
    let mut stale = fields.clone();
    stale["state"] = json!("idle");
    broken("idle", &stale)?;
    let diagnostic = format!("{:#}", list(db, None).unwrap_err());
    assert!(
        diagnostic.contains("decode simulator broken"),
        "{diagnostic}"
    );
    assert!(diagnostic.contains("unknown field `state`"), "{diagnostic}");
    Ok(())
}

mod performance;

/// Simulators as their rows keep them, which take every part of their
/// shape.
pub(super) fn records() -> Vec<Record> {
    let records = json!([
        {
            "udid": "U", "device": "phone", "runtime": "ios", "lease_name": "default",
            "reason": "first launch", "last_used": 42, "error": "boot failed",
            "installed_apps": 2, "acquirer": {"kind": "agent", "space_id": "work"},
        },
        {
            "udid": null, "device": "tablet", "runtime": "ios", "lease_name": null,
            "reason": null, "last_used": 7, "error": null, "installed_apps": null,
            "acquirer": {"kind": "user"},
        },
        {
            "udid": "V", "device": "phone", "runtime": "ios", "lease_name": "app",
            "reason": null, "last_used": 9, "error": null, "installed_apps": 0,
            "acquirer": {"kind": "demo", "execution_id": "run"},
        },
    ]);
    serde_json::from_value(records).unwrap()
}
