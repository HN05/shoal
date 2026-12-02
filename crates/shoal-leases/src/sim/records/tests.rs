use super::*;
use crate::store::Store;
use serde_json::{Value, json};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::sim::{SimRequest, SimulatorState};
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

/// The lease `default` of the workspace `owner`, as [`record`] names it.
fn lease(owner: &SpaceId) -> (&SpaceId, &str) {
    (owner, "default")
}

fn booted(error: Option<&str>, owner: &SpaceId) -> impl FnOnce(&mut Simulator) {
    let (error, owner) = (error.map(str::to_owned), owner.clone());
    move |sim| sim.finish_boot(owner, error)
}

#[tokio::test]
async fn transitions_and_reopens_keep_ownership() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("state.db");
    let store = Store::open(path.clone(), crate::migrations::TESTED).await?;
    let mut connection = open_database(&path)?;
    let before = shoal_store::test_support::write(&mut connection)?;
    let db = &before;
    let (a, b) = (SpaceId::from("A"), SpaceId::from("B"));
    insert(db, &record("b", Some("A"), None))?;
    insert(db, &record("a", None, Some("A")))?;
    insert(db, &record("c", None, None))?;
    assert_eq!(ids(db, Some(&a))?, ["a", "b"]);
    assert_eq!(ids(db, None)?, ["a", "b", "c"]);
    record_boot(db, "b", lease(&a), booted(None, &a))?;
    assert_eq!(ids(db, Some(&a))?, ["a", "b"]);
    let released = record_released(db, "b", lease(&a), None, Some(2))?;
    assert!(matches!(released, SimRelease::Released(Some(_))));
    assert_eq!(ids(db, Some(&a))?, ["a", "b"]);

    // The persisted claim changes owner before boot updates the previous owner.
    let request = SimRequest::new("default".into());
    record_claimed(db, "b", |sim| sim.claim(&b, request, Acquirer::User))?;
    assert_eq!(ids(db, Some(&a))?, ["a"]);
    assert_eq!(ids(db, Some(&b))?, ["b"]);
    // The reopened store migrates what the claim committed.
    before.commit()?;
    drop(store);
    drop(Store::open(path, crate::migrations::TESTED).await?);
    let db = &shoal_store::test_support::write(&mut connection)?;
    assert_eq!(ids(db, Some(&b))?, ["b"]);
    let failed = record_boot(db, "b", lease(&b), booted(Some("boot failed"), &b))?;
    assert_eq!(failed.state, SimulatorState::Failed);
    assert_eq!(ids(db, Some(&a))?, ["a"]);
    assert_eq!(ids(db, Some(&b))?, ["b"]);
    delete(db, "b")?;
    assert!(ids(db, Some(&b))?.is_empty());
    Ok(())
}

/// The simulator `id` as the store holds it.
fn stored(db: &Connection, id: &str) -> Result<Option<Simulator>> {
    find(db, id)
}

/// The simulator `id` as another path left it, with `change` made.
fn changed(db: &Write<'_>, id: &str, change: impl FnOnce(&mut Simulator)) {
    let mut sim = stored(db, id).unwrap().expect("the simulator");
    change(&mut sim);
    delete(db, id).unwrap();
    insert(db, &sim).unwrap();
}

/// Record the simulator `sim` of the lease `default` of `A` in `state`.
fn recorded_in(db: &Write<'_>, state: SimulatorState) -> Result<()> {
    let mut sim = record("sim", Some("A"), None);
    sim.state = state;
    insert(db, &sim)
}

/// The refusal `result` holds.
fn failure<T>(result: Result<T>) -> String {
    match result {
        Ok(_) => panic!("the write went ahead"),
        Err(error) => format!("{error:#}"),
    }
}

#[test]
fn a_release_leaves_a_lease_another_release_ended() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db)?;
    let a = SpaceId::from("A");
    recorded_in(db, SimulatorState::Leased)?;
    changed(db, "sim", |sim| sim.release(None));

    let released = record_released(db, "sim", lease(&a), None, Some(4))?;
    assert!(matches!(released, SimRelease::Released(None)));
    assert_eq!(stored(db, "sim")?.unwrap().installed_apps, None);
    delete(db, "sim")?;
    let released = record_released(db, "sim", lease(&a), None, Some(4))?;
    assert!(matches!(released, SimRelease::Released(None)));
    assert!(stored(db, "sim")?.is_none());
    Ok(())
}

#[test]
fn a_release_for_a_holder_keeps_a_lease_another_holder_took() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db)?;
    let a = SpaceId::from("A");
    recorded_in(db, SimulatorState::Leased)?;
    let agent = Acquirer::Agent {
        space_id: a.clone(),
    };

    let released = record_released(db, "sim", lease(&a), Some(&agent), None)?;
    assert!(matches!(released, SimRelease::Kept));
    assert_eq!(stored(db, "sim")?.unwrap().state, SimulatorState::Leased);
    Ok(())
}

#[test]
fn a_release_refuses_a_lease_claimed_again_since_it_was_read() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db)?;
    let a = SpaceId::from("A");
    recorded_in(db, SimulatorState::Leased)?;
    changed(db, "sim", |sim| sim.state = SimulatorState::Booting);

    let refused = failure(record_released(db, "sim", lease(&a), None, None));
    assert!(refused.contains("became booting"), "{refused}");
    assert_eq!(stored(db, "sim")?.unwrap().state, SimulatorState::Booting);
    Ok(())
}

#[test]
fn a_claim_refuses_a_device_another_claim_took() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db)?;
    let mut sim = record("sim", None, Some("A"));
    sim.state = SimulatorState::Idle;
    insert(db, &sim)?;
    let request = SimRequest::new("default".into());
    changed(db, "sim", |sim| {
        sim.claim(&"B".into(), request.clone(), Acquirer::User);
    });
    let claim = |sim: &mut Simulator| sim.claim(&"C".into(), request.clone(), Acquirer::User);

    let refused = failure(record_claimed(db, "sim", claim));
    assert!(refused.contains("is booting"), "{refused}");
    let held = stored(db, "sim")?.unwrap();
    assert_eq!(held.workspace_id, Some(SpaceId::from("B")));
    delete(db, "sim")?;
    let refused = failure(record_claimed(db, "sim", claim));
    assert!(refused.contains("was deleted"), "{refused}");
    assert!(stored(db, "sim")?.is_none());
    Ok(())
}

#[test]
fn a_boot_records_its_outcome_over_the_simulator_as_the_store_holds_it() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db)?;
    let a = SpaceId::from("A");
    recorded_in(db, SimulatorState::Booting)?;
    record_found_device(db, "sim", "U")?;

    let leased = record_boot(db, "sim", lease(&a), booted(None, &a))?;
    assert_eq!(stored(db, "sim")?.unwrap().udid.as_deref(), Some("U"));
    assert_eq!(leased.state, SimulatorState::Leased);
    Ok(())
}

#[test]
fn a_boot_refuses_a_device_that_moved_or_went_while_it_booted() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db)?;
    let a = SpaceId::from("A");
    recorded_in(db, SimulatorState::Booting)?;
    changed(db, "sim", |sim| sim.state = SimulatorState::Failed);

    let refused = failure(record_boot(db, "sim", lease(&a), booted(None, &a)));
    assert!(refused.contains("became failed"), "{refused}");
    assert_eq!(stored(db, "sim")?.unwrap().state, SimulatorState::Failed);
    changed(db, "sim", |sim| {
        (sim.state, sim.workspace_id) = (SimulatorState::Booting, Some("B".into()));
    });
    let refused = failure(record_boot(db, "sim", lease(&a), booted(None, &a)));
    assert!(refused.contains("another lease"), "{refused}");
    delete(db, "sim")?;
    let refused = failure(record_boot(db, "sim", lease(&a), booted(None, &a)));
    assert!(refused.contains("was deleted"), "{refused}");
    assert!(stored(db, "sim")?.is_none());
    Ok(())
}

#[test]
fn a_found_device_is_recorded_only_on_a_simulator_without_one() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db)?;
    recorded_in(db, SimulatorState::Booting)?;
    changed(db, "sim", |sim| sim.udid = Some("V".into()));

    record_found_device(db, "sim", "U")?;
    assert_eq!(stored(db, "sim")?.unwrap().udid.as_deref(), Some("V"));
    // A deleted simulator stays deleted.
    delete(db, "sim")?;
    record_found_device(db, "sim", "U")?;
    assert!(stored(db, "sim")?.is_none());
    Ok(())
}

#[test]
fn a_holder_is_recorded_only_while_the_lease_stays() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db)?;
    let a = SpaceId::from("A");
    recorded_in(db, SimulatorState::Leased)?;
    let agent = Acquirer::Agent {
        space_id: a.clone(),
    };
    let leased = &[SimulatorState::Leased];
    let held = record_holder(db, "sim", lease(&a), leased, |_| agent.clone())?;
    assert_eq!(held.map(|sim| sim.acquirer), Some(agent.clone()));
    assert_eq!(stored(db, "sim")?.unwrap().acquirer, agent);

    changed(db, "sim", |sim| sim.release(None));
    assert!(record_holder(db, "sim", lease(&a), leased, |_| agent.clone())?.is_none());
    assert_eq!(stored(db, "sim")?.unwrap().acquirer, Acquirer::User);
    delete(db, "sim")?;
    assert!(record_holder(db, "sim", lease(&a), leased, |_| agent.clone())?.is_none());
    assert!(stored(db, "sim")?.is_none());

    recorded_in(db, SimulatorState::Failed)?;
    let refused = failure(record_holder(db, "sim", lease(&a), leased, |_| {
        agent.clone()
    }));
    assert!(refused.contains("is failed"), "{refused}");
    Ok(())
}

#[test]
fn a_simulator_round_trips_through_its_columns_and_record() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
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
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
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
