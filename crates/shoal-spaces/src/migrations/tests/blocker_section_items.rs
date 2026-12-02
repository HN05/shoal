//! Migration 14: the sections migration 13 moved blockers into are queued
//! for writing, with the items their blockers name in their issues'
//! repositories.
use anyhow::Result;
use shoal_store::test_support::schemas::{migrate_to, samples::quiet_floor};

use crate::SCHEMA;

#[test]
fn the_blockers_moved_into_sections_queue_their_issues_and_own_items() -> Result<()> {
    let mut db = quiet_floor()?;
    migrate_to(&mut db, &SCHEMA, 13)?;
    let blocker = |kind: &str, target: &str, recorded: &str| {
        format!(
            "{{\"kind\":\"{kind}\",\"target\":\"{target}\",\"name\":\"n\",\"reason\":\"r\",\
             \"recorded\":{recorded}}}"
        )
    };
    let listed = r#"{"section":{"issue":"https://forge.example/o/r/issues/42","state":"listing"}}"#;
    let dependency =
        r#"{"dependency":{"issue":"https://forge.example/o/r/issues/42","state":"written"}}"#;
    let records = [
        blocker("pr", "https://forge.example/o/r/pulls/5", listed),
        blocker("space", "other", listed),
        blocker("pr", "https://forge.example/o/other/pulls/6", listed),
        blocker("issue", "https://forge.example/o/r/issues/7", dependency),
    ];
    db.execute_batch(
        "INSERT INTO spaces(id,record) VALUES ('s','{}');
         INSERT INTO space_progress(space_id,record) VALUES ('s','{\"updated_at\":1}');",
    )?;
    for (position, record) in (0_i64..).zip(records) {
        db.execute(
            "INSERT INTO space_blockers(space_id,position,record) VALUES ('s',?1,?2)",
            rusqlite::params![position, record],
        )?;
    }

    migrate_to(&mut db, &SCHEMA, 14)?;

    let queued = db
        .prepare("SELECT item FROM blocker_section_items ORDER BY item")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    assert_eq!(
        queued,
        [
            "https://forge.example/o/r/issues/42",
            "https://forge.example/o/r/pulls/5"
        ]
    );
    Ok(())
}
