use anyhow::Result;
use rusqlite::Connection;

use crate::schema::FLOOR_RELEASE;
use crate::test_support::schemas::{at_floor, generated::contents};
use crate::{CORE, Key, State, snapshots};

fn assert_refused_unchanged(mut db: Connection) -> Result<()> {
    let before = contents(&db, |_| true)?;
    let Err(error) = super::open(&mut db, &[&CORE]) else {
        panic!("opened a store with an incomplete upgrade");
    };
    let message = format!("{error:#}");
    assert!(message.contains(FLOOR_RELEASE), "{message}");
    assert_eq!(contents(&db, |_| true)?, before);
    Ok(())
}

#[test]
fn an_old_snapshot_stops_sql_migrations_before_they_start() -> Result<()> {
    let db = at_floor(&CORE)?;
    let snapshot = snapshots::build(&State::empty(CORE.kinds))?;
    snapshots::insert(&db, &snapshot)?;
    db.execute("UPDATE snapshots SET version=?1", [CORE.floor - 1])?;
    assert_refused_unchanged(db)
}

#[test]
fn state_entries_before_the_first_upgrade_snapshot_require_recovery() -> Result<()> {
    let db = at_floor(&CORE)?;
    crate::kinds::put_moved(
        &db,
        "last_ids",
        &Key::new("threads"),
        None,
        &serde_json::json!({"kind": "threads", "id": 1}),
    )?;
    assert_refused_unchanged(db)
}

#[test]
fn a_database_without_state_can_open_before_its_first_snapshot() -> Result<()> {
    let mut db = at_floor(&CORE)?;
    super::open(&mut db, &[&CORE])?;
    Ok(())
}
