use super::*;
use crate::journal::JournalRecord;
use crate::test_support::{journal, migrated, seeds, write};
use rusqlite::Connection;
use shoal_protocol::events::{ShoalEventDetails, ShoalEventKind, SpaceEvent};
use std::path::Path;

const DAY: i64 = 24 * 60 * 60;

/// Noon on day 30, when packing packs days up to 28.
const NOW: i64 = 30 * DAY + 12 * 60 * 60;

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

/// Journal an event of the space `id` at `seconds`, and return its
/// sequence number.
fn journal_at(db: &Connection, id: &str, seconds: i64) -> Result<i64> {
    let details = shoal_protocol::test_support::workspace_event(
        id,
        id,
        Path::new("/work"),
        SpaceEvent::Renamed,
    );
    seeds::space_event_at(db, &details, at(seconds))
}

/// Journal an event of Shoal itself at `seconds`.
fn journal_shoal(db: &Write<'_>, seconds: i64) -> Result<()> {
    let record = JournalRecord::Shoal(ShoalEventDetails::new(ShoalEventKind::DaemonStarted));
    let entry = log::NewEntry {
        at: at(seconds),
        space: None,
        thread: None,
        change: log::Change::Journal {
            kind: "daemon_started",
            value: &record,
        },
    };
    log::append(db, &entry)?;
    Ok(())
}

/// The space of each event left, in order, and the highest sequence
/// number pruned.
fn left(db: &Connection) -> Result<(Vec<Option<String>>, i64)> {
    let spaces = (journal::entries(db)?.into_iter())
        .map(|entry| entry.space.map(|space| space.as_str().to_owned()))
        .collect();
    let pruned = db.query_row("SELECT id FROM journal_pruned", [], |row| row.get(0))?;
    Ok((spaces, pruned))
}

#[test]
fn forgetting_a_gone_space_removes_its_events_a_batch_at_a_time() -> Result<()> {
    let mut db = migrated()?;
    let db = &write(&mut db)?;
    journal::clear(db)?;
    // A day of events that packing moves into a block, then a batch and
    // more in rows.
    for _ in 0..3 {
        journal_at(db, "gone", 27 * DAY)?;
    }
    journal_at(db, "kept", 27 * DAY)?;
    log::pack_all(db, at(NOW))?;
    let mut newest_gone = 0;
    for _ in 0..BATCH + 1 {
        newest_gone = journal_at(db, "gone", 30 * DAY)?;
    }

    let mut writes = 0;
    while forget_space(db, &"gone".into())? {
        writes += 1;
    }

    let (spaces, pruned) = left(db)?;
    assert_eq!((writes, spaces), (2, vec![Some("kept".to_owned())]));
    assert_eq!(pruned, newest_gone);
    Ok(())
}

#[test]
fn forgetting_a_gone_space_keeps_its_usage() -> Result<()> {
    let mut db = migrated()?;
    let db = &write(&mut db)?;
    journal::clear(db)?;
    journal_at(db, "gone", NOW)?;
    let usage = log::NewEntry {
        at: at(NOW),
        space: Some(&"gone".into()),
        thread: None,
        change: log::Change::Usage(&"a response"),
    };
    let kept = log::append(db, &usage)?;

    while forget_space(db, &"gone".into())? {}

    let all = log::Query::after(Sequence::START, 10);
    let left: Vec<_> = (log::entries(db, &all)?.into_iter())
        .filter(|entry| entry.header.class != EntryClass::State)
        .map(|entry| (entry.header.sequence, entry.header.class))
        .collect();
    assert_eq!(left, [(kept, EntryClass::Usage)]);
    Ok(())
}

#[test]
fn forgetting_spaces_keeps_those_that_came_back() -> Result<()> {
    let mut db = migrated()?;
    let db = &write(&mut db)?;
    // Recording a space journals its creation, so the spaces come first.
    db.execute_batch(
        "INSERT INTO spaces(id,repository_id,record) VALUES ('back',NULL,'{\"name\":\"back\",\"created_at\":0}');
         INSERT INTO removed_spaces(space_id,repository_id,expires_at,record)
             VALUES ('restored',NULL,unixepoch()+60,'{}');",
    )?;
    crate::test_support::seeds::rows_recorded(db)?;
    journal::clear(db)?;
    journal_at(db, "restored", NOW)?;
    journal_at(db, "back", NOW)?;

    assert!(!forget_space(db, &"restored".into())?);
    assert!(!forget_space(db, &"back".into())?);
    let (spaces, pruned) = left(db)?;
    let spaces: Vec<_> = spaces.into_iter().flatten().collect();
    assert_eq!(
        (spaces, pruned),
        (vec!["restored".into(), "back".into()], 0)
    );
    Ok(())
}

#[test]
fn the_gone_spaces_are_those_with_events_and_nothing_else_that_keeps_them() -> Result<()> {
    let mut db = migrated()?;
    let db = &write(&mut db)?;
    db.execute_batch(
        "INSERT INTO spaces(id,repository_id,record) VALUES ('here',NULL,'{\"name\":\"here\",\"created_at\":0}');
         INSERT INTO removed_spaces(space_id,repository_id,expires_at,record)
             VALUES ('restorable',NULL,unixepoch()+60,'{}');",
    )?;
    crate::test_support::seeds::rows_recorded(db)?;
    let expires_at = shoal_protocol::time::UnixTime::now() + std::time::Duration::from_secs(60);
    crate::test_support::seeds::removed_files(db, &"filed".into(), expires_at);
    journal::clear(db)?;
    for space in ["here", "restorable", "filed", "packed"] {
        journal_at(db, space, 27 * DAY)?;
    }
    log::pack_all(db, at(NOW))?;
    journal_at(db, "recent", NOW)?;

    let mut gone: Vec<String> = (gone_spaces(&db.read())?.into_iter())
        .map(|id| id.as_str().to_owned())
        .collect();
    gone.sort();
    assert_eq!(gone, ["packed", "recent"]);
    Ok(())
}

#[test]
fn forgetting_shoal_s_events_keeps_newer_ones_and_every_space_s() -> Result<()> {
    let mut db = migrated()?;
    let db = &write(&mut db)?;
    journal::clear(db)?;
    // A block of Shoal's events on day 27 that the cutoff splits.
    journal_shoal(db, 27 * DAY)?;
    let oldest = log::last_sequence(db)?.get();
    journal_shoal(db, 27 * DAY + 12 * 60 * 60)?;
    journal_at(db, "space", 27 * DAY)?;
    log::pack_all(db, at(NOW))?;
    journal_shoal(db, NOW)?;

    while forget_shoal_before(db, at(27 * DAY + 60 * 60))? {}

    assert_eq!(
        left(db)?,
        (vec![None, Some("space".to_owned()), None], oldest)
    );
    Ok(())
}
