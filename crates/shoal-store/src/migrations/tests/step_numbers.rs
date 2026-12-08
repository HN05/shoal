//! Migration 452: a progress event numbers its current step from 1.
use serde_json::json;

use super::*;

#[test]
fn a_progress_event_numbers_its_current_step_from_one() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 451)?;
    crate::log::migrating::prepare(&db)?;
    let bodies = [
        (
            "progress_changed",
            json!({"progress": {"current": 0, "steps": []}}),
        ),
        (
            "progress_changed",
            json!({"progress": {"current": null, "steps": []}}),
        ),
        ("renamed", json!({"name": "fix", "current": 0})),
    ];
    for (kind, value) in &bodies {
        let entry = crate::log::NewEntry {
            at: shoal_protocol::time::UnixTime::from_seconds(1),
            space: None,
            thread: None,
            change: crate::log::Change::Journal { kind, value },
        };
        crate::log::migrating::append(&db, &entry)?;
    }

    migrate_to(&mut db, 452)?;

    assert_eq!(
        journal_records(&db)?,
        [
            json!({"progress": {"current": 1, "steps": []}}),
            json!({"progress": {"current": null, "steps": []}}),
            json!({"name": "fix", "current": 0}),
        ]
    );
    Ok(())
}
