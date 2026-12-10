//! The migrations that take space blockers off the forge.
use anyhow::Result;
use serde_json::{Value, json};
use shoal_store::Key;
use shoal_store::kinds::{kept_moved, put_moved};
use shoal_store::test_support::schemas::{migrate_to, samples::quiet_floor};

use crate::migrations::SCHEMA;

#[test]
fn the_queued_dependency_writes_and_removals_go() -> Result<()> {
    let mut db = quiet_floor(&SCHEMA)?;
    migrate_to(&mut db, &SCHEMA, 28)?;
    let (issue, blocker) = (
        "https://forge.example/o/r/issues/42",
        "https://forge.example/o/r/issues/12",
    );
    let key = Key::of(&[issue, blocker]);
    let pair = json!({"issue": issue, "blocker": blocker});
    put_moved(&db, "blocker_dependency_writes", &key, None, &pair)?;
    put_moved(&db, "blocker_dependency_removals", &key, None, &pair)?;
    assert_eq!(kept_moved::<Value>(&db, "blocker_dependency_writes")?.len(), 1);

    migrate_to(&mut db, &SCHEMA, 29)?;

    for kind in ["blocker_dependency_writes", "blocker_dependency_removals"] {
        assert!(kept_moved::<Value>(&db, kind)?.is_empty(), "{kind}");
    }
    Ok(())
}
