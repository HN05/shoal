//! The migrations that record the packages on the hub as operations of the
//! hub's operations tables, whose states say where each stands.
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{Value, json};
use shoal_store::test_support::schemas::{migrate_to, samples::quiet_floor};

use super::super::SCHEMA;

/// Each operation's subject, kind, state and record in `table` of `db`.
fn operations(db: &Connection, table: &str) -> Result<Vec<(String, String, String, Value)>> {
    let mut statement = db.prepare(&format!(
        "SELECT subject,kind,state,record FROM {table} ORDER BY subject"
    ))?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    rows.map(|row| {
        let (subject, kind, state, record) = row?;
        Ok((subject, kind, state, serde_json::from_str(&record)?))
    })
    .collect()
}

fn operation(subject: &str, state: &str, record: Value) -> (String, String, String, Value) {
    (subject.into(), "package".into(), state.into(), record)
}

#[test]
fn each_space_s_package_sends_become_an_operation_changed_while_the_hub_lacked_some() -> Result<()>
{
    let mut db = quiet_floor()?;
    migrate_to(&mut db, &SCHEMA, 18)?;
    db.execute_batch(
        "INSERT INTO spaces(id,record) VALUES ('fix','{}'),('plan','{}');
         INSERT INTO hub_package_states(space_id,record)
            VALUES ('fix','{\"sent\":\"a\",\"tried_at\":5,\"unsent_since\":6}'),
                ('plan','{\"sent\":\"b\"}');",
    )?;
    migrate_to(&mut db, &SCHEMA, 19)?;
    let expected = [
        operation(
            "fix",
            "changed",
            json!({"sent": "a", "tried_at": 5, "unsent_since": 6}),
        ),
        operation("plan", "current", json!({"sent": "b"})),
    ];
    assert_eq!(operations(&db, "hub_member_operations")?, expected);
    Ok(())
}

#[test]
fn each_package_of_a_listed_space_becomes_an_operation_and_one_that_outlived_its_space_goes()
-> Result<()> {
    let mut db = quiet_floor()?;
    migrate_to(&mut db, &SCHEMA, 19)?;
    db.execute_batch(
        "INSERT INTO hub_members(id,kind,public_key,record)
            VALUES ('laptop','machine','k1','{\"name\":\"laptop\",\"joined_at\":1}'),
                ('desk','machine','k2','{\"name\":\"desk\",\"joined_at\":1}');
         INSERT INTO hub_spaces(space_id,member_id,summary,record)
            VALUES ('fix','laptop','{\"message\":{}}','{\"number\":1,\"reported_at\":1}'),
                ('moved','desk','{\"message\":{}}','{\"number\":2,\"reported_at\":1}');
         INSERT INTO hub_packages(space_id,member_id,start,handed_over,record)
            VALUES ('fix','laptop','{\"message\":{\"name\":\"repo\"}}',1,
                    '{\"built_at\":5,\"size\":3,\"kept_at\":6,\"within\":\"plan\"}'),
                ('moved','laptop',NULL,0,'{\"built_at\":5,\"size\":3,\"kept_at\":6}'),
                ('ended','laptop',NULL,0,'{\"built_at\":5,\"size\":3,\"kept_at\":6}');",
    )?;
    migrate_to(&mut db, &SCHEMA, 20)?;
    let expected = [operation(
        "fix",
        "handed_over",
        json!({"member": "laptop", "built_at": 5, "size": 3, "kept_at": 6, "within": "plan",
            "start": {"message": {"name": "repo"}}}),
    )];
    assert_eq!(operations(&db, "hub_directory_operations")?, expected);
    Ok(())
}
