//! Migration 8: each restart becomes an operation of the agents'
//! operations table, begun or waiting as its row says.
use anyhow::Result;
use serde_json::{Value, json};
use shoal_store::test_support::schemas::{migrate_to, samples::quiet_floor};

use crate::SCHEMA;

#[test]
fn each_restart_becomes_an_operation_in_the_state_it_reached() -> Result<()> {
    let mut db = quiet_floor()?;
    migrate_to(&mut db, &SCHEMA, 7)?;
    db.execute_batch(
        "INSERT INTO spaces(id,record) VALUES ('a','{}'), ('b','{}');
         INSERT INTO agent_restarts(space_id,restart,asked_by,recorded_at,generation,execution,
                 begun)
             VALUES ('a','{\"wait\":true}','00000000-0000-0000-0000-000000000000',5,'g1',
                     'run-a',0),
                 ('b','{}','asker',3,'g2','run-b',1);",
    )?;

    migrate_to(&mut db, &SCHEMA, 8)?;

    let mut statement = db
        .prepare("SELECT subject,kind,state,record,created_at FROM agent_operations ORDER BY id")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, i64>(4)?,
        ))
    })?;
    let migrated = rows
        .map(|row| {
            let (subject, kind, state, record, created_at) = row?;
            let record: Value = serde_json::from_str(&record)?;
            Ok((subject, kind, state, record, created_at))
        })
        .collect::<Result<Vec<_>>>()?;
    let expected = [
        (
            "b",
            "begun",
            json!({"execution": "run-b", "asked_by": "asker", "restart": {}}),
            3,
        ),
        (
            "a",
            "waiting",
            json!({"execution": "run-a", "restart": {"wait": true}}),
            5,
        ),
    ]
    .map(|(subject, state, record, created_at)| {
        let (subject, state) = (subject.to_owned(), state.to_owned());
        (subject, "restart".to_owned(), state, record, created_at)
    });
    assert_eq!(migrated, expected);
    Ok(())
}
