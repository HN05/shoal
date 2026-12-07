//! References across the boundary between record kinds and the tables that
//! have not moved into records. TEMP triggers on each connection record
//! what a write's SQL deletes and inserts of them, and the write's commit
//! settles that against the records, as `docs/design/daemon.md` says under
//! References across the boundary.
use anyhow::{Result, bail};
use rusqlite::Connection;

use crate::kinds::{Key, KindInfo, OnRemove, Target};
use crate::schema::Schema;

/// A column of a table that names a record of a kind, which a schema
/// declares where its foreign key would have.
pub struct TableReference {
    pub table: &'static str,
    pub column: &'static str,
    pub kind: &'static str,
    /// What removing the record does to the row.
    pub on_remove: OnRemove,
}

/// The references that cross between a store's kinds and its tables.
#[derive(Default)]
pub(crate) struct Boundary {
    /// The table columns that kinds refer to, whose deletions their
    /// commits settle.
    referred: Vec<(&'static str, &'static str)>,
    /// The table columns that refer to kinds.
    referring: Vec<&'static TableReference>,
}

/// A table row a write deleted, by the column a kind refers to it by.
pub(crate) struct Deleted {
    pub table: &'static str,
    pub column: &'static str,
    pub key: Key,
}

impl Deleted {
    pub fn target(&self) -> Target {
        Target::Table {
            table: self.table,
            column: self.column,
        }
    }
}

impl Boundary {
    /// The boundary of `kinds` and the tables of `schemas`.
    pub fn of(schemas: &[&'static Schema], kinds: &[&'static dyn KindInfo]) -> Self {
        let mut referred = Vec::new();
        for info in kinds {
            for reference in info.referring() {
                if let Target::Table { table, column } = reference.target
                    && !referred.contains(&(table, column))
                {
                    referred.push((table, column));
                }
            }
        }
        let referring = (schemas.iter())
            .flat_map(|schema| schema.table_references)
            .collect();
        Self {
            referred,
            referring,
        }
    }

    /// Give `db` the TEMP tables and triggers that record the boundary's
    /// deletions and references, unless it has them all. A connection that
    /// a store with more kinds wrote on keeps its triggers, whose records
    /// this boundary's commits leave out.
    pub fn install(&self, db: &Connection) -> Result<()> {
        let (tables, triggers): (i64, i64) = (db.prepare_cached(
            "SELECT count(*) FILTER (WHERE type='table'), count(*) FILTER (WHERE type='trigger')
                FROM temp.sqlite_schema WHERE name LIKE 'boundary_%'",
        )?)
        .query_row([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let expected = self.referred.len() + 2 * self.referring.len();
        if tables == 2 && triggers >= expected as i64 {
            return Ok(());
        }
        db.execute_batch(&self.sql())?;
        Ok(())
    }

    /// The SQL that makes the TEMP tables and triggers.
    fn sql(&self) -> String {
        let mut sql = String::from(
            "CREATE TEMP TABLE IF NOT EXISTS boundary_deleted(
                tbl TEXT NOT NULL, col TEXT NOT NULL, key TEXT NOT NULL);
            CREATE TEMP TABLE IF NOT EXISTS boundary_referenced(
                tbl TEXT NOT NULL, col TEXT NOT NULL, key TEXT NOT NULL);\n",
        );
        for (table, column) in &self.referred {
            sql.push_str(&format!(
                r#"CREATE TEMP TRIGGER IF NOT EXISTS "boundary_deleted_{table}_{column}" AFTER DELETE ON main."{table}"
                WHEN OLD."{column}" IS NOT NULL BEGIN
                    INSERT INTO boundary_deleted VALUES ('{table}', '{column}', CAST(OLD."{column}" AS TEXT));
                END;
"#
            ));
        }
        for reference in &self.referring {
            let (table, column) = (reference.table, reference.column);
            let insert = format!(
                r#"WHEN NEW."{column}" IS NOT NULL BEGIN
                    INSERT INTO boundary_referenced VALUES ('{table}', '{column}', CAST(NEW."{column}" AS TEXT));
                END;
"#
            );
            sql.push_str(&format!(
                r#"CREATE TEMP TRIGGER IF NOT EXISTS "boundary_inserted_{table}_{column}" AFTER INSERT ON main."{table}" {insert}"#
            ));
            sql.push_str(&format!(
                r#"CREATE TEMP TRIGGER IF NOT EXISTS "boundary_updated_{table}_{column}" AFTER UPDATE OF "{column}" ON main."{table}" {insert}"#
            ));
        }
        sql
    }

    /// Delete the rows whose cascading reference names the record `key`
    /// of `kind`, and clear the column of those whose reference clears.
    pub fn settle_referring_rows(&self, tx: &Connection, kind: &str, key: &Key) -> Result<()> {
        for reference in self.referring_to(kind, OnRemove::Cascade) {
            let (table, column) = (reference.table, reference.column);
            tx.execute(
                &format!(r#"DELETE FROM "{table}" WHERE "{column}"=?1"#),
                [key.as_str()],
            )?;
        }
        for reference in self.referring_to(kind, OnRemove::Clear) {
            let (table, column) = (reference.table, reference.column);
            tx.execute(
                &format!(r#"UPDATE "{table}" SET "{column}"=NULL WHERE "{column}"=?1"#),
                [key.as_str()],
            )?;
        }
        Ok(())
    }

    /// Refuse the removal of the record `key` of `kind` while a row whose
    /// reference refuses it names it.
    pub fn refuse_referring_rows(&self, tx: &Connection, kind: &str, key: &Key) -> Result<()> {
        for reference in self.referring_to(kind, OnRemove::Refuse) {
            if row_exists(tx, reference.table, reference.column, key)? {
                bail!(
                    "the {kind} {key} cannot go while a row of {} refers to it",
                    reference.table
                );
            }
        }
        Ok(())
    }

    fn referring_to(
        &self,
        kind: &str,
        on_remove: OnRemove,
    ) -> impl Iterator<Item = &&'static TableReference> {
        (self.referring.iter())
            .filter(move |reference| reference.kind == kind && reference.on_remove == on_remove)
    }
}

/// Forget what the triggers recorded before a write began.
pub(crate) fn clear(tx: &Connection) -> Result<()> {
    tx.execute_batch("DELETE FROM boundary_deleted; DELETE FROM boundary_referenced;")?;
    Ok(())
}

/// The rows the write's SQL deleted that kinds refer to, since the last
/// take.
pub(crate) fn take_deleted(tx: &Connection, boundary: &Boundary) -> Result<Vec<Deleted>> {
    let mut statement = tx.prepare_cached("SELECT tbl,col,key FROM boundary_deleted")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut deleted = Vec::new();
    for row in rows {
        let (table, column, key) = row?;
        let referred = (boundary.referred.iter()).find(|(t, c)| *t == table && *c == column);
        if let Some(&(table, column)) = referred {
            deleted.push(Deleted {
                table,
                column,
                key: Key::new(key),
            });
        }
    }
    tx.prepare_cached("DELETE FROM boundary_deleted")?
        .execute([])?;
    Ok(deleted)
}

/// The records the write's SQL made rows refer to, each with the
/// reference that names it.
pub(crate) fn take_referenced(
    tx: &Connection,
    boundary: &Boundary,
) -> Result<Vec<(&'static TableReference, Key)>> {
    let mut statement = tx.prepare_cached("SELECT tbl,col,key FROM boundary_referenced")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut referenced = Vec::new();
    for row in rows {
        let (table, column, key) = row?;
        let reference = (boundary.referring.iter())
            .find(|reference| reference.table == table && reference.column == column);
        if let Some(reference) = reference {
            referenced.push((*reference, Key::new(key)));
        }
    }
    tx.prepare_cached("DELETE FROM boundary_referenced")?
        .execute([])?;
    Ok(referenced)
}

/// Whether a row of `table` holds `key` in `column`.
pub(crate) fn row_exists(tx: &Connection, table: &str, column: &str, key: &Key) -> Result<bool> {
    crate::exists(
        tx,
        &format!(r#"SELECT 1 FROM "{table}" WHERE "{column}"=?1"#),
        [key.as_str()],
    )
}
