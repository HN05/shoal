//! Migrations 428 and 429: each repository move and removal becomes an
//! operation of the repositories' operations table, whose state says how
//! far it got.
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

#[test]
fn each_removal_becomes_an_operation_in_the_state_it_reached_and_by_whom() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 428)?;
    for (id, contribution) in [("a", false), ("b", false), ("c", true)] {
        db.execute(
            "INSERT INTO repositories(id,path,contribution,record) VALUES (?1,?1,?2,'{}')",
            rusqlite::params![id, contribution],
        )?;
    }
    db.execute_batch(
        "INSERT INTO repository_removals(repository_id,directory_id,workspace_paths)
            VALUES ('a','1:2','[\"/work/fix\"]');
        INSERT INTO repository_removals(repository_id,deleting_files) VALUES ('b',1);
        INSERT INTO repository_removals(repository_id,directory_id) VALUES ('c','1:3');",
    )?;
    migrate_to(&mut db, 429)?;
    let mut statement =
        db.prepare("SELECT subject,kind,state,record FROM repository_operations ORDER BY subject")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    let migrated = rows
        .map(|row| {
            let (subject, kind, state, record) = row?;
            Ok((subject, kind, state, serde_json::from_str(&record)?))
        })
        .collect::<Result<Vec<(String, String, String, Value)>>>()?;
    let expected = [
        (
            "a",
            "removing_spaces",
            json!({"directory_id": "1:2", "workspace_paths": ["/work/fix"]}),
        ),
        ("b", "deleting_files", json!({"workspace_paths": []})),
        // A contribution's removal resumes through cleanup's check.
        (
            "c",
            "removing_spaces",
            json!({"directory_id": "1:3", "workspace_paths": [], "unattended": true}),
        ),
    ]
    .map(|(subject, state, record)| {
        (
            subject.to_owned(),
            "removal".to_owned(),
            state.to_owned(),
            record,
        )
    });
    assert_eq!(migrated, expected);
    Ok(())
}
