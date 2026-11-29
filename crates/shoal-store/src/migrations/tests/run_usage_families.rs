//! Migration 343: a command's runs keep the family of its key.
use super::*;

/// A database of [`FLOOR_RELEASE`] that has taken the migrations up to
/// `version`.
fn migrated_to(version: i64) -> Result<Connection> {
    let mut db = at_floor()?;
    for batch in batches_after(FLOOR) {
        let batch: Vec<_> = (batch.into_iter())
            .filter(|(target, ..)| *target <= version)
            .collect();
        if !batch.is_empty() {
            apply_batch(&mut db, &batch)?;
        }
    }
    Ok(db)
}

#[test]
fn a_command_s_runs_take_the_family_of_its_arguments() -> Result<()> {
    let mut db = migrated_to(342)?;
    db.execute_batch(
        r#"INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
        INSERT INTO run_usage(repository_id,kind,key,ended_at,peak_memory,whole,oom_killed)
            VALUES ('repo','command','{"argv":["cargo","nextest","run","-E","test(x)"]}',1,9,1,0),
                ('repo','command','{"named":"test"}',2,9,1,0),
                ('repo','seed_build','"seed"',3,9,1,0);"#,
    )?;
    migrate(&mut db)?;
    let mut statement = db.prepare("SELECT kind,family FROM run_usage ORDER BY ended_at")?;
    let families = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, Option<String>)>>>()?;
    assert_eq!(
        families,
        [
            (
                "command".into(),
                Some(r#"["cargo","nextest","run"]"#.into())
            ),
            ("command".into(), None),
            ("seed_build".into(), None),
        ]
    );
    Ok(())
}
