//! A database with many owners, where a query of one owner's rows shows
//! whether it reads only that owner's or every owner's.
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::Result;
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use rusqlite::{Connection, StatementStatus};

use crate::Schema;

/// A database with the current core schema whose ten owners each hold two
/// ports, resource leases and executions.
pub fn populated_database() -> Result<Connection> {
    populated_database_with(&[])
}

/// [`populated_database`] with core and `schemas`.
pub fn populated_database_with(schemas: &[&'static Schema]) -> Result<Connection> {
    let db = super::migrated_with(schemas)?;
    db.execute_batch(
        "PRAGMA foreign_keys=ON;
        INSERT INTO resource_pools VALUES ('global','pool','{}');",
    )?;
    add_owners(&db, 0, 10)?;
    Ok(db)
}

fn add_owners(db: &Connection, start: i64, end: i64) -> Result<()> {
    for n in start..end {
        let owner = format!("owner-{n}");
        db.execute(
            "INSERT INTO repositories(id,number,path,record) VALUES (?1,(SELECT COALESCE(MAX(number),0)+1 FROM repositories),?1,'{\"source\":\"/repo\",\"last_used\":1,\"workspaces_dir\":\"/repo\",\"shared_url\":null}')",
            [&owner],
        )?;
        db.execute(
            "INSERT INTO spaces(id,repository_id,record) VALUES (?1,?1,?2)",
            rusqlite::params![owner, super::seeds::space_record(&owner)],
        )?;
        db.execute(
            "INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir) VALUES (?1,?1,'main','ready','abc','/admin')",
            [&owner],
        )?;
        // Insert in reverse name order to exercise the explicit list ordering.
        for name in ["z", "a"] {
            let id = format!("{owner}-{name}");
            let port = 1000 + n * 2 + i64::from(name == "a");
            db.execute(
                r#"INSERT INTO ports VALUES (?1,?2,?3,?2,'{"reason":"retained"}')"#,
                rusqlite::params![owner, name, port],
            )?;
            db.execute(r#"INSERT INTO resource_leases(id,workspace_id,scope,pool,name,mode,acquirer,
                    acquirer_id,record)
                VALUES (?1,?2,'global','pool',?3,'read','user','00000000-0000-0000-0000-000000000000',
                    '{"resource":"member","reason":"retained","created_at":123}')"#,
                [&id, &owner, name])?;
            db.execute(
                "INSERT INTO executions(id,space_id,state) VALUES (?1,?2,'running')",
                [&id, &owner],
            )?;
        }
    }
    Ok(())
}

pub fn check_owner_query(sql: &str, table: &str, owner_column: &str) -> Result<()> {
    let db = populated_database()?;
    check_query_growth(&db, sql, table, owner_column, "owner-0")
}

/// Check that `sql`, a read of `owner`'s rows of `table`, searches the index
/// on `owner_column` and takes no more steps as `db` gains other owners.
pub fn check_query_growth(
    db: &Connection,
    sql: &str,
    table: &str,
    owner_column: &str,
    owner: &str,
) -> Result<()> {
    let mut baseline = None;
    for end in [10, 100, 1000] {
        if end > 10 {
            add_owners(db, end / 10, end)?;
        }
        let plan = db
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?
            .query_map([owner], |row| row.get::<_, String>(3))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        assert!(
            plan.iter()
                .any(|step| step.contains(&format!("SEARCH {table}"))
                    && step.contains("INDEX")
                    && step.contains(&format!("{owner_column}=?"))),
            "{plan:?}"
        );
        let mut statement = db.prepare(sql)?;
        let rows = statement
            .query_map([owner], |row| row.get::<_, rusqlite::types::Value>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        assert!(!rows.is_empty());
        assert_eq!(statement.get_status(StatementStatus::FullscanStep), 0);
        let steps = statement.get_status(StatementStatus::VmStep);
        eprintln!(
            "{table}: {end} owners, {} rows, {steps} VM steps; {plan:?}",
            rows.len()
        );
        if let Some((expected_rows, initial_steps)) = &baseline {
            assert_eq!(&rows, expected_rows);
            // Allow planner/VM overhead changes, but not work linear in other owners.
            assert!(
                steps <= initial_steps * 2,
                "{table}: {initial_steps} -> {steps}"
            );
        } else {
            baseline = Some((rows, steps));
        }
    }
    Ok(())
}

/// How many statements `read` runs on `db`, with what it returns.
pub fn statements_run<T>(db: &mut Connection, read: impl FnOnce(&Connection) -> T) -> (T, usize) {
    let count = Arc::new(AtomicUsize::new(0));
    let counter = count.clone();
    let tracer = move |_: TraceEvent<'_>| {
        counter.fetch_add(1, Ordering::Relaxed);
    };
    let statements = TraceEventCodes::SQLITE_TRACE_STMT;
    db.trace_v2(statements, Some(tracer)).unwrap();
    let read = read(db);
    db.trace_v2(statements, None::<fn(TraceEvent<'_>)>).unwrap();
    (read, count.load(Ordering::Relaxed))
}
