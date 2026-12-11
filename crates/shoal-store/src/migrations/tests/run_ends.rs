//! Migration 471: a command's run records how it ended.
use serde_json::json;

use super::*;

#[test]
fn a_command_s_run_records_how_it_ended() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 470)?;
    crate::log::migrating::prepare(&db)?;
    let bodies = [
        (
            "command_ran",
            json!({"command": {"peak": 1, "whole": true}}),
        ),
        (
            "command_ran",
            json!({"command": {"peak": 2, "whole": false}}),
        ),
        ("renamed", json!({"name": "fix", "whole": true})),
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

    migrate_to(&mut db, 471)?;

    assert_eq!(
        journal_records(&db)?,
        [
            json!({"command": {"peak": 1, "end": "finished"}}),
            json!({"command": {"peak": 2, "end": "stopped"}}),
            json!({"name": "fix", "whole": true}),
        ]
    );
    Ok(())
}
