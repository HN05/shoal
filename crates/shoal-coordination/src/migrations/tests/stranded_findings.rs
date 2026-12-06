//! Migration 11: the findings a one-shot review held when it went reach no
//! one, so they go; every other thread stays.
use anyhow::Result;
use shoal_store::test_support::schemas::{migrate_to, samples::quiet_floor};

use crate::SCHEMA;

#[test]
fn a_gone_reviews_held_findings_go_and_other_threads_stay() -> Result<()> {
    let mut db = quiet_floor(&SCHEMA)?;
    migrate_to(&mut db, &SCHEMA, 10)?;
    let record = r#"{"kind":"review","name":"Unclear","created_at":1}"#;
    for (id, opener, held) in [(1, "shoal", 1), (2, "shoal", 0), (3, "space", 1)] {
        db.execute("INSERT INTO threads(id,number) VALUES (?1,?1)", [id])?;
        db.execute(
            "INSERT INTO thread_states(id,space_id,opener,holder_id,held,record)
                VALUES (?1,'work',?2,'work',?3,?4)",
            rusqlite::params![id, opener, held, record],
        )?;
        db.execute(
            "INSERT INTO thread_posts(thread_id,sender,record) VALUES (?1,'shoal','{}')",
            [id],
        )?;
    }

    migrate_to(&mut db, &SCHEMA, 11)?;

    let ids = |sql: &str| -> Result<Vec<i64>> {
        Ok(db
            .prepare(sql)?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    };
    assert_eq!(ids("SELECT id FROM thread_states ORDER BY id")?, [2, 3]);
    assert_eq!(
        ids("SELECT thread_id FROM thread_posts ORDER BY thread_id")?,
        [2, 3]
    );
    Ok(())
}
