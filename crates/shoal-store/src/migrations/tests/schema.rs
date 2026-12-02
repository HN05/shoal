//! What the schema's triggers do: number spaces, and journal their events in
//! the transaction that changes them, which removal keeps.
use super::*;

/// A database with the current schema that holds the repository `repo`,
/// its workspace `workspace` and that workspace's running execution
/// `execution`.
fn seeded() -> Result<Connection> {
    let db = crate::test_support::migrated()?;
    db.execute_batch(
        "PRAGMA foreign_keys=ON;
        INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
        BEGIN;
        INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
            VALUES ('workspace','/work','worker','ready','abc','/admin');
        INSERT INTO spaces(id,repository_id,record)
            VALUES ('workspace','repo','{\"name\":\"worker\",\"created_at\":0}');
        COMMIT;
        INSERT INTO executions(id,space_id,state) VALUES ('execution','workspace','running');",
    )?;
    Ok(db)
}

#[test]
fn new_spaces_take_the_smallest_number_no_space_holds() -> Result<()> {
    let db = seeded()?;
    db.execute_batch(
        "INSERT INTO spaces(id,repository_id,record)
             VALUES ('second','repo','{\"name\":\"second\",\"created_at\":0}');
         INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir) VALUES ('second','/second','second','ready','abc','/admin');
         INSERT INTO spaces(id,repository_id,record)
             VALUES ('chat','repo','{\"name\":\"chat\",\"mode\":\"chat\",\"created_at\":0}');
         DELETE FROM spaces WHERE id='second';
         INSERT INTO spaces(id,repository_id,record)
             VALUES ('reused','repo','{\"name\":\"reused\",\"mode\":\"chat\",\"created_at\":0}'),('next','repo','{\"name\":\"next\",\"mode\":\"chat\",\"created_at\":0}');
         UPDATE spaces SET record='{\"name\":\"renamed\",\"created_at\":0}' WHERE id='workspace';",
    )?;
    assert_eq!(
        space_numbers(&db)?,
        [
            ("chat".into(), 3),
            ("next".into(), 4),
            ("renamed".into(), 1),
            ("reused".into(), 2),
            ("user".into(), 0)
        ]
    );
    Ok(())
}

/// Every space's name and number, by name.
fn space_numbers(db: &Connection) -> Result<Vec<(String, i64)>> {
    Ok(db
        .prepare("SELECT record,number FROM spaces")?
        .query_map([], |r| {
            let name = crate::space_records::name(r, "record")?;
            Ok((name.to_string(), r.get(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map(|mut spaces| {
            spaces.sort();
            spaces
        })?)
}

#[test]
fn lifecycle_events_commit_and_roll_back_with_state() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    migrate(&mut db)?;
    db.execute(
        "INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1)",
        [],
    )?;
    let tx = db.transaction()?;
    tx.execute_batch(
        "INSERT INTO workspaces(id,path,branch,state,observed_branch,base_commit,git_dir)
            VALUES ('w','/work','worker','preparing','worker','abc','/admin');
         INSERT INTO spaces(id,repository_id,record) VALUES ('w','repo','{\"name\":\"worker\",\"created_at\":0}');",
    )?;
    tx.execute("UPDATE workspaces SET state='ready' WHERE id='w'", [])?;
    tx.rollback()?;
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM space_events", [], |r| r
            .get::<_, i64>(0))?,
        0
    );

    db.execute_batch(
        "BEGIN;
         INSERT INTO workspaces(id,path,branch,state,observed_branch,base_commit,git_dir)
            VALUES ('w','/work','worker','preparing','worker','abc','/admin');
         INSERT INTO spaces(id,repository_id,record) VALUES ('w','repo','{\"name\":\"worker\",\"created_at\":0}');
         COMMIT;",
    )?;
    db.execute(
        "UPDATE workspaces SET state='failed',error='setup error' WHERE id='w'",
        [],
    )?;
    db.execute(
        "UPDATE workspaces SET state='ready',error=NULL WHERE id='w'",
        [],
    )?;
    // The completion's writer journals it, and a trigger its withdrawal.
    db.execute(
        "INSERT INTO space_completion(space_id,record) VALUES ('w','{}')",
        [],
    )?;
    db.execute("DELETE FROM space_completion WHERE space_id='w'", [])?;
    db.execute(
        "UPDATE workspaces SET observed_branch=NULL WHERE id='w'",
        [],
    )?;
    db.execute("DELETE FROM spaces WHERE id='w'", [])?;
    let records = db
        .prepare("SELECT record FROM space_events ORDER BY id")?
        .query_map([], |r| r.get::<_, String>(0))?
        .map(|r| Ok(serde_json::from_str::<serde_json::Value>(&r?)?))
        .collect::<Result<Vec<_>>>()?;
    let kinds: Vec<_> = records
        .iter()
        .map(|r| r["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "created",
            "setup_failed",
            "ready",
            "undone",
            "branch_changed"
        ]
    );
    assert_eq!(records[1]["error"], "setup error");
    assert!(records[4]["branch"].is_null());
    assert!(records.iter().all(|r| r["space_id"] == "w"
        && r["space_kind"] == "workspace"
        && r["repository_id"] == "repo"));
    Ok(())
}

#[test]
fn each_space_keeps_its_newest_bulk_events_and_every_other() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    migrate(&mut db)?;
    let insert = |db: &Connection, space: &str, kind: &str, bulk: bool| {
        db.execute(
            "INSERT INTO space_events(space_id,kind,bulk,record)
                VALUES (?1,?2,?3,json_object('kind',?2,'space_id',?1))",
            rusqlite::params![space, kind, bulk],
        )
    };
    let tx = db.transaction()?;
    insert(&tx, "busy", "created", false)?;
    insert(&tx, "quiet", "created", false)?;
    insert(&tx, "quiet", "agent_state", true)?;
    insert(&tx, "busy", "item_activity", false)?;
    for turn in 0..600 {
        let kind = match turn % 2 {
            0 => "agent_state",
            _ => "item_activity",
        };
        insert(&tx, "busy", kind, true)?;
    }
    tx.commit()?;
    let count = |space: &str, bulk: bool| -> Result<i64> {
        Ok(db.query_row(
            "SELECT COUNT(*) FROM space_events WHERE space_id=?1 AND bulk=?2",
            rusqlite::params![space, bulk],
            |r| r.get(0),
        )?)
    };
    assert_eq!(count("busy", true)?, 500);
    assert_eq!(count("busy", false)?, 2);
    assert_eq!((count("quiet", true)?, count("quiet", false)?), (1, 1));
    let oldest_bulk: i64 = db.query_row(
        "SELECT MIN(id) FROM space_events WHERE space_id='busy' AND bulk",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(oldest_bulk, 105);
    db.execute("DELETE FROM space_events", [])?;
    insert(&db, "busy", "created", false)?;
    assert_eq!(db.last_insert_rowid(), 605);
    Ok(())
}

/// The journal's records, oldest first.
fn journal(db: &Connection) -> Result<Vec<shoal_protocol::events::EventDetails>> {
    db.prepare("SELECT record FROM space_events ORDER BY id")?
        .query_map([], |row| row.get::<_, String>(0))?
        .map(|record| Ok(serde_json::from_str(&record?)?))
        .collect()
}

#[test]
fn renames_and_children_reach_their_spaces_logs() -> Result<()> {
    use shoal_protocol::events::{EventKind, SpaceEvent};
    let mut db = Connection::open_in_memory()?;
    migrate(&mut db)?;
    db.execute_batch(
        "BEGIN;
         INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
         INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
             VALUES ('parent','/plan','plan','ready','abc','/admin');
         INSERT INTO spaces(id,repository_id,record)
             VALUES ('parent','repo','{\"name\":\"plan\",\"created_at\":0}');
         INSERT INTO space_parents(space_id,parent_id) VALUES ('child','parent');
         INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
             VALUES ('child','/fix','fix','ready','abc','/admin');
         INSERT INTO spaces(id,repository_id,record)
             VALUES ('child','repo','{\"name\":\"fix\",\"created_at\":0}');
         INSERT INTO space_parents(space_id,parent_id) VALUES ('chat','parent');
         INSERT INTO spaces(id,repository_id,record)
             VALUES ('chat','repo','{\"name\":\"helper\",\"mode\":\"chat\",\"created_at\":0}');
         UPDATE spaces SET record='{\"name\":\"Fix login\",\"created_at\":0}' WHERE id='child';
         UPDATE workspaces SET branch='fix/login' WHERE id='child';
         DELETE FROM spaces WHERE id='chat';
         DELETE FROM spaces WHERE id='child';
         COMMIT;",
    )?;
    let events: Vec<_> = journal(&db)?
        .into_iter()
        .filter(|event| !matches!(event.kind(), EventKind::Created | EventKind::Ready))
        .map(|event| {
            let space = event.space_id.to_string();
            let kind = event.kind();
            let detail = match &event.event {
                SpaceEvent::ChildCreated { child } | SpaceEvent::ChildRemoved { child } => {
                    Some(child.name.to_string())
                }
                SpaceEvent::Renamed => Some(format!(
                    "{} {}",
                    event.name,
                    event.branch().map(ToString::to_string).unwrap_or_default()
                )),
                _ => None,
            };
            (space, kind, detail)
        })
        .collect();
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(
        events,
        [
            ("parent".into(), EventKind::ChildCreated, some("fix")),
            ("parent".into(), EventKind::ChildCreated, some("helper")),
            (
                "child".into(),
                EventKind::Renamed,
                some("Fix login fix/login")
            ),
            ("parent".into(), EventKind::ChildRemoved, some("helper")),
            ("parent".into(), EventKind::ChildRemoved, some("Fix login")),
        ]
    );
    Ok(())
}

#[test]
fn a_workspace_s_creation_takes_the_base_recorded_after_it() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    migrate(&mut db)?;
    db.execute_batch(
        "BEGIN;
         INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
         INSERT INTO workspaces(id,path,branch,state,pending_plan)
             VALUES ('w','/fix','fix','preparing','{}');
         INSERT INTO spaces(id,repository_id,record)
             VALUES ('w','repo','{\"name\":\"fix\",\"created_at\":0}');
         UPDATE workspaces SET base_commit='abc',base_ref='refs/heads/main' WHERE id='w';
         UPDATE workspaces SET base_ref='refs/heads/other' WHERE id='w';
         COMMIT;",
    )?;
    let created: Vec<_> = journal(&db)?
        .into_iter()
        .filter_map(|event| match event.event {
            shoal_protocol::events::SpaceEvent::Created { base_ref, .. } => Some(base_ref),
            _ => None,
        })
        .collect();
    assert_eq!(created, [Some("refs/heads/main".to_owned())]);
    Ok(())
}
