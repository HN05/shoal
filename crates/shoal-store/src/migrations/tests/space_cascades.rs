//! Migrations 371 and 372: the rows a space has in other tables go with its
//! record, through foreign keys.
use super::*;

/// The values of `column` in `table`, in order.
fn values(db: &Connection, table: &str, column: &str) -> Result<Vec<String>> {
    Ok(db
        .prepare(&format!("SELECT {column} FROM {table} ORDER BY {column}"))?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

#[test]
fn rows_of_a_gone_space_go_and_the_rest_leave_with_their_space() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 370)?;
    db.execute_batch(
        "INSERT INTO spaces(id,name) VALUES ('talk','talk'),('other','other');
         INSERT INTO space_parents(space_id,parent_id)
             VALUES ('talk','elsewhere'),('gone','talk');
         INSERT INTO space_sleep(space_id,sleep) VALUES ('talk','turn'),('gone','turn');
         INSERT INTO executions(id,space_id,state) VALUES ('run','talk','running'),
             ('lost','gone','running');
         INSERT INTO alerts(created_at,kind,sender,recipient_id,message)
             VALUES (1,'info','shoal','talk','to talk'),(1,'info','shoal','gone','to gone'),
                 (1,'info','shoal',NULL,'to the user');
         INSERT INTO agent_queue(id,kind,name,agent,plan,env,state,created_at,space_id,
                 scope_space_id)
             VALUES ('unrecorded','launch','new','claude','{}','{}','queued',1,NULL,'talk'),
                 ('elsewhere','launch','other','claude','{}','{}','queued',1,'other','talk'),
                 ('lost','launch','new','claude','{}','{}','queued',1,NULL,'gone');",
    )?;

    migrate_to(&mut db, 372)?;
    assert_eq!(values(&db, "space_parents", "space_id")?, ["talk"]);
    assert_eq!(values(&db, "space_sleep", "space_id")?, ["talk"]);
    assert_eq!(values(&db, "executions", "id")?, ["run"]);
    assert_eq!(
        values(&db, "alerts", "message")?,
        ["to talk", "to the user"]
    );
    assert_eq!(
        values(&db, "agent_queue", "id")?,
        ["elsewhere", "unrecorded"]
    );

    db.execute("DELETE FROM spaces WHERE id='talk'", [])?;
    for (table, column) in [
        ("space_parents", "space_id"),
        ("space_sleep", "space_id"),
        ("executions", "id"),
    ] {
        assert!(values(&db, table, column)?.is_empty(), "{table}");
    }
    assert_eq!(values(&db, "alerts", "message")?, ["to the user"]);
    // A launch that recorded its space stays when the space that queued it
    // goes; one that has not goes with it.
    assert_eq!(values(&db, "agent_queue", "id")?, ["elsewhere"]);
    Ok(())
}
