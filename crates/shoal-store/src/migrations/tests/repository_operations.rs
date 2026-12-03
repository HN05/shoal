//! Migration 428: each repository move becomes an operation of the
//! repositories' operations table, whose state says whether its records
//! name its destination.
use super::*;
use serde_json::{Value, json};

/// Each operation's subject, kind, state and record after migrating the
/// moves of `repositories`, each switched or not, through migration 428.
fn migrated(repositories: &[(&str, bool)]) -> Result<Vec<(String, String, String, Value)>> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 427)?;
    for (id, switched) in repositories {
        db.execute(
            "INSERT INTO repositories(id,path,record) VALUES (?1,?1,'{}')",
            [id],
        )?;
        db.execute(
            "INSERT INTO repository_moves
                (repository_id,source,destination,source_id,destination_id,states,switched)
                VALUES (?1,'/old','/new','1:2','1:3','{\"work\":\"ready\"}',?2)",
            rusqlite::params![id, switched],
        )?;
    }
    migrate_to(&mut db, 428)?;
    let mut statement =
        db.prepare("SELECT subject,kind,state,record FROM repository_operations ORDER BY subject")?;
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

#[test]
fn each_move_becomes_an_operation_in_the_state_it_reached() -> Result<()> {
    let record = json!({"source": "/old", "destination": "/new", "source_id": "1:2",
        "destination_id": "1:3", "states": {"work": "ready"}});
    let migrated = migrated(&[("a", false), ("b", true)])?;
    let expected = [("a", "moving"), ("b", "switched")].map(|(subject, state)| {
        (
            subject.to_owned(),
            "move".to_owned(),
            state.to_owned(),
            record.clone(),
        )
    });
    assert_eq!(migrated, expected);
    Ok(())
}
