use super::*;
use crate::log::{self, Change, NewEntry};
use crate::test_support::{seeded, seeds, write};
use shoal_protocol::time::UnixTime;

fn event(db: &Connection, space: &str, repository: &str, kind: &str, time: i64) -> Result<()> {
    let value = serde_json::json!({"repository_id": repository});
    let entry = NewEntry {
        at: UnixTime::from_seconds(time),
        space: Some(&space.into()),
        thread: None,
        change: Change::Journal {
            kind,
            value: &value,
        },
    };
    log::append_on(db, &entry)?;
    Ok(())
}

#[test]
fn absent_spaces_take_the_last_removal_or_last_event_by_sequence() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 488)?;
    let future = UnixTime::from_seconds(4_000_000_000);
    seeded(&mut db, |tx| {
        seeds::bare_space(tx, &"live".into())?;
        seeds::removal_record(tx, &"restorable".into(), None);
        seeds::removed_files(tx, &"files".into(), future);
        Ok(())
    })?;
    event(&db, "restorable", "old", "removed", 90)?;
    event(&db, "restorable", "packed", "removed", 20)?;
    event(&db, "files", "old", "created", 30)?;
    event(&db, "task", "packed", "created", 60)?;
    log::pack_all(&db, UnixTime::from_seconds(1_000_000))?;
    event(&db, "restorable", "later", "file_removed", 100)?;
    event(&db, "files", "row", "removed", 40)?;
    event(&db, "files", "later", "file_removed", 50)?;
    event(&db, "task", "row", "renamed", 10)?;

    migrate(&mut db)?;
    let tx = write(&mut db)?;
    let state = tx.state();
    let retained: Vec<_> = crate::journal::retention::deletions(&state)
        .map(|d| {
            (
                d.space_id.as_str(),
                d.repository_id.as_ref().unwrap().as_str(),
                d.removed_at.seconds(),
            )
        })
        .collect();
    assert_eq!(
        retained,
        [
            ("files", "row", 40),
            ("restorable", "packed", 20),
            ("task", "row", 10)
        ]
    );
    Ok(())
}
