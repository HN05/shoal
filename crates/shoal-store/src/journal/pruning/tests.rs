use super::*;
use crate::test_support::{migrated, seeds, write};
use rusqlite::{Connection, params};
use shoal_protocol::events::{ShoalEventDetails, ShoalEventKind, SpaceEvent};
use std::path::Path;

/// Journal an event of the space `id`, `age` seconds ago.
fn journal(db: &Connection, id: &str, age: i64) -> Result<()> {
    let details = shoal_protocol::test_support::workspace_event(
        id,
        id,
        Path::new("/work"),
        SpaceEvent::Renamed,
    );
    let row = seeds::space_event(db, &details)?;
    db.execute(
        "UPDATE space_events SET created_at=unixepoch()-?2 WHERE id=?1",
        params![row, age],
    )?;
    Ok(())
}

/// Journal an event of Shoal itself, `age` seconds ago.
fn journal_shoal(db: &Write<'_>, age: i64) -> Result<()> {
    crate::journal::append_shoal(db, &ShoalEventDetails::new(ShoalEventKind::DaemonStarted))?;
    db.execute(
        "UPDATE space_events SET created_at=unixepoch()-?2 WHERE id=?1",
        params![db.last_insert_rowid(), age],
    )?;
    Ok(())
}

/// The space of each event left, in order, and the highest ID pruned.
fn left(db: &Connection) -> Result<(Vec<Option<String>>, i64)> {
    let spaces = db
        .prepare("SELECT space_id FROM space_events ORDER BY id")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let pruned = db.query_row("SELECT id FROM journal_pruned", [], |row| row.get(0))?;
    Ok((spaces, pruned))
}

#[test]
fn forgetting_spaces_keeps_those_that_came_back() -> Result<()> {
    let mut db = migrated()?;
    let db = &write(&mut db)?;
    // Recording a space journals its creation, so the spaces come first.
    db.execute_batch(
        "INSERT INTO spaces(id,repository_id,record) VALUES ('back',NULL,'{\"name\":\"back\",\"created_at\":0}');
         INSERT INTO removed_spaces(space_id,repository_id,chat,expires_at,record)
             VALUES ('restored',NULL,1,unixepoch()+60,'{}');",
    )?;
    db.execute("DELETE FROM space_events", [])?;
    journal(db, "gone", 0)?;
    journal(db, "kept", 0)?;
    journal(db, "gone", 0)?;
    let newest_gone = db.last_insert_rowid();
    journal(db, "restored", 0)?;
    journal(db, "back", 0)?;
    forget_spaces(db, &["gone".into(), "restored".into(), "back".into()])?;
    let (spaces, pruned) = left(db)?;
    let spaces: Vec<_> = spaces.into_iter().flatten().collect();
    assert_eq!(spaces, ["kept", "restored", "back"]);
    assert!(
        pruned >= newest_gone,
        "pruned up to {pruned}, below {newest_gone}"
    );
    Ok(())
}

#[test]
fn forgetting_shoal_s_events_keeps_newer_ones_and_every_space_s() -> Result<()> {
    let mut db = migrated()?;
    let db = &write(&mut db)?;
    db.execute("DELETE FROM space_events", [])?;
    journal_shoal(db, 120)?;
    let oldest = db.last_insert_rowid();
    journal(db, "space", 120)?;
    journal_shoal(db, 0)?;
    forget_shoal_before(db, UnixTime::now() - std::time::Duration::from_secs(60))?;
    assert_eq!(left(db)?, (vec![Some("space".to_owned()), None], oldest));
    Ok(())
}

#[test]
fn a_space_keeps_only_its_newest_high_volume_events() -> Result<()> {
    let mut db = migrated()?;
    let db = &write(&mut db)?;
    db.execute("DELETE FROM space_events", [])?;
    let bulk = |id: &str| {
        let details = shoal_protocol::test_support::workspace_event(
            id,
            id,
            Path::new("/work"),
            SpaceEvent::AgentState {
                agent_state: shoal_protocol::events::AgentStateEvent { state: None },
            },
        );
        seeds::space_event(db, &details)
    };
    journal(db, "busy", 0)?;
    let oldest_bulk = bulk("busy")?;
    let second_bulk = bulk("busy")?;
    bulk("other")?;
    for _ in 1..BULK_KEPT {
        bulk("busy")?;
    }
    let kept: i64 = db.query_row(
        "SELECT COUNT(*) FROM space_events WHERE space_id='busy' AND bulk AND id>=?1",
        [second_bulk],
        |row| row.get(0),
    )?;
    let (spaces, pruned) = left(db)?;
    assert_eq!(
        (spaces.len() as i64, kept, pruned),
        (BULK_KEPT + 2, BULK_KEPT, oldest_bulk)
    );
    Ok(())
}
