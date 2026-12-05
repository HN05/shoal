//! A database with a row of each record the store's mappers read, and the
//! check that a mapper reads its columns by name.
use anyhow::Result;
use rusqlite::{Connection, Row};
use serde::Serialize;

/// A database with the current schema holding the repository `repo`, its
/// workspace `workspace`, that workspace's port `web` and its execution
/// `execution`.
pub fn mapped_rows() -> Result<Connection> {
    let db = super::migrated()?;
    db.execute_batch(
        r#"INSERT INTO repositories(id,number,path,name,record)
                VALUES ('repo',7,'/checkout','project','{"source":"origin","last_used":42,
                    "workspaces_dir":"/workspaces","shared_url":null}');
            INSERT INTO spaces(id,repository_id,record,number)
                VALUES ('workspace','repo','{"name":"worker","created_at":0}',1);
            INSERT INTO workspaces(id,path,branch,state,record,
                base_commit,base_ref,git_dir,setup_finished)
                VALUES ('workspace','/work','feature','failed','{"error":"setup error"}',
                    'abc','refs/heads/main','/git/worktrees/worker',1);
            INSERT INTO ports(workspace_id,name,port,env_var,record)
                VALUES ('workspace','web',12345,'WEB_PORT','{"reason":null}');
            INSERT INTO executions(id,space_id,state,record)
                VALUES ('execution','workspace','unknown','{"wrapper":{"pid":123,"birth":"wrapper"},
                    "child":{"pid":456,"birth":"child"},"group_id":456,"agent":"claude"}');"#,
    )?;
    Ok(db)
}

/// Check that `mapper` reads the one row of `table` as `expected` from
/// `columns`, and from them reordered after an unrelated column.
pub fn check_columns<T: Serialize>(
    db: &Connection,
    table: &str,
    columns: &str,
    mapper: fn(&Row<'_>) -> rusqlite::Result<T>,
    expected: serde_json::Value,
) -> Result<()> {
    // Exercise the shared projection and a reordered projection with an
    // unrelated leading column, as a changed schema or query might supply.
    let reordered = format!(
        "'extra' AS unrelated,{}",
        columns.split(',').rev().collect::<Vec<_>>().join(",")
    );
    for projection in [columns, &reordered] {
        let record = db.query_row(&format!("SELECT {projection} FROM {table}"), [], mapper)?;
        assert_eq!(serde_json::to_value(record)?, expected);
    }
    Ok(())
}
