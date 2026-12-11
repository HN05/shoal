//! The record of a multi-step operation that must survive a restart: one
//! row of its subsystem's operations table, whose shape
//! [`operations_table!`](crate::operations_table) declares once.
//! [`docs/design/daemon.md`](../../../../docs/design/daemon.md#operations-recorded-in-the-store)
//! says when a workflow keeps one.
use std::fmt::Display;
use std::marker::PhantomData;

use anyhow::{Context, Result, ensure};
use rusqlite::types::{FromSql, ToSql, ValueRef};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::Write;
use crate::records::{Json, StoredRecord};

/// The SQL that creates the operations table `$table`, whose subjects are
/// rows of the table `$subjects`, of core or of the subsystem's schema, by
/// their `id` or the key column `$key`. A subsystem's migration takes its
/// table from it. A new kind or state is a value of the columns, so it
/// needs no migration.
#[macro_export]
macro_rules! operations_table {
    ($table:literal, $subjects:literal) => {
        $crate::operations_table!($table, $subjects, "id")
    };
    ($table:literal, $subjects:literal, $key:literal) => {
        concat!(
            "CREATE TABLE ",
            $table,
            " (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    subject TEXT NOT NULL REFERENCES ",
            $subjects,
            "(",
            $key,
            ") ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    kind TEXT NOT NULL,
    state TEXT NOT NULL,
    claim INTEGER REFERENCES claims(id) ON DELETE SET NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    created_at INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX ",
            $table,
            "_subjects ON ",
            $table,
            "(subject, kind);
CREATE INDEX ",
            $table,
            "_ages ON ",
            $table,
            "(created_at);
"
        )
    };
}

/// A subsystem's operations table, which
/// [`operations_table!`](crate::operations_table) created.
pub trait OperationsTable {
    const TABLE: &'static str;
    /// What an operation works on, such as a space.
    type Subject: ToSql + FromSql;
    /// The closed set of the subsystem's kinds of operation.
    type Kind: Copy + Display + ToSql + FromSql;
    /// The record, one enum by kind, that its `record` column holds.
    type Record: StoredRecord;
}

/// An operation's ID in its table or kind.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(transparent)]
pub struct OperationId(pub(crate) i64);

impl Display for OperationId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// The ID a request names, such as a worker's step: the store refuses one
/// that names no operation of the kind the request reads.
impl From<i64> for OperationId {
    fn from(id: i64) -> Self {
        Self(id)
    }
}

impl From<OperationId> for i64 {
    fn from(id: OperationId) -> Self {
        id.0
    }
}

impl ToSql for OperationId {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        self.0.to_sql()
    }
}

impl FromSql for OperationId {
    fn column_result(value: ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        i64::column_result(value).map(Self)
    }
}

/// One operation as its row holds it. Its state stays text until its
/// kind decodes it, since each kind has a closed set of its own.
pub struct Operation<T: OperationsTable> {
    pub id: OperationId,
    pub subject: T::Subject,
    pub kind: T::Kind,
    state: String,
    /// Whether a claim of this daemon run carries out its current step.
    /// Startup releases the claims of earlier runs, so a step a crash cut
    /// off is unclaimed.
    pub claimed: bool,
    pub record: <T::Record as StoredRecord>::Value,
    table: PhantomData<T>,
}

impl<T: OperationsTable> Operation<T> {
    /// Its state, as the closed set `S` of its kind reads it, refusing a
    /// state that is none of `S`'s.
    pub fn state<S: FromSql>(&self) -> Result<S> {
        S::column_result(ValueRef::Text(self.state.as_bytes())).with_context(|| {
            format!(
                "{} {} of kind {} holds the unknown state {}",
                T::TABLE,
                self.id,
                self.kind,
                self.state
            )
        })
    }
}

const COLUMNS: &str = "id,subject,kind,state,claim IS NOT NULL,record";

fn operation<T: OperationsTable>(row: &Row<'_>) -> Result<Operation<T>> {
    let id: OperationId = row.get(0)?;
    let record: Json<T::Record> =
        (row.get(5)).with_context(|| format!("the record of {} {id}", T::TABLE))?;
    Ok(Operation {
        id,
        subject: row.get(1)?,
        kind: row.get(2)?,
        state: row.get(3)?,
        claimed: row.get(4)?,
        record: record.into_inner(),
        table: PhantomData,
    })
}

fn query<T: OperationsTable>(
    db: &Connection,
    condition: &str,
    values: impl rusqlite::Params,
) -> Result<Vec<Operation<T>>> {
    let table = T::TABLE;
    let mut statement = db.prepare(&format!(
        "SELECT {COLUMNS} FROM {table} {condition} ORDER BY created_at, id"
    ))?;
    let mut rows = statement.query(values)?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        found.push(operation(row)?);
    }
    Ok(found)
}

/// Record a new operation of `kind` on `subject` in its first `state`.
pub fn start<T: OperationsTable>(
    tx: &Write<'_>,
    subject: &T::Subject,
    kind: T::Kind,
    state: &dyn ToSql,
    record: <T::Record as StoredRecord>::Value,
) -> Result<OperationId> {
    let table = T::TABLE;
    tx.execute(
        &format!("INSERT INTO {table}(subject,kind,state,record) VALUES (?1,?2,?3,?4)"),
        params![subject, kind, state, Json::<T::Record>::new(record)],
    )?;
    Ok(OperationId(tx.last_insert_rowid()))
}

/// The operation `id`, while it runs.
pub fn get<T: OperationsTable>(db: &Connection, id: OperationId) -> Result<Option<Operation<T>>> {
    Ok(query(db, "WHERE id=?1", [id])?.pop())
}

/// The operations on `subject`, oldest first.
pub fn of_subject<T: OperationsTable>(
    db: &Connection,
    subject: &T::Subject,
) -> Result<Vec<Operation<T>>> {
    query(db, "WHERE subject=?1", [subject])
}

/// The operations of `kind`, oldest first.
pub fn of_kind<T: OperationsTable>(db: &Connection, kind: T::Kind) -> Result<Vec<Operation<T>>> {
    query(db, "WHERE kind=?1", [kind])
}

/// Every operation of the table, oldest first.
pub fn all<T: OperationsTable>(db: &Connection) -> Result<Vec<Operation<T>>> {
    query(db, "", params![])
}

/// Whether an operation of `kind` works on `subject`.
pub fn exists<T: OperationsTable>(
    db: &Connection,
    subject: &T::Subject,
    kind: T::Kind,
) -> Result<bool> {
    let table = T::TABLE;
    Ok(db
        .query_row(
            &format!("SELECT 1 FROM {table} WHERE subject=?1 AND kind=?2"),
            params![subject, kind],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Replace the record of the operation `id`, which a decision changed.
pub fn rewrite<T: OperationsTable>(
    tx: &Write<'_>,
    id: OperationId,
    record: <T::Record as StoredRecord>::Value,
) -> Result<()> {
    let table = T::TABLE;
    let written = tx.execute(
        &format!("UPDATE {table} SET record=?2 WHERE id=?1"),
        params![id, Json::<T::Record>::new(record)],
    )?;
    ensure!(written == 1, "{table} has no operation {id}");
    Ok(())
}

/// Record that `claim`, a claim of this daemon run, carries out the
/// current step of the operation `id`. Releasing the claim clears it.
pub fn claim<T: OperationsTable>(tx: &Write<'_>, id: OperationId, claim: &dyn ToSql) -> Result<()> {
    let table = T::TABLE;
    let written = tx.execute(
        &format!("UPDATE {table} SET claim=?2 WHERE id=?1"),
        params![id, claim],
    )?;
    ensure!(written == 1, "{table} has no operation {id}");
    Ok(())
}

/// Forget the operation `id`, which finished or was undone.
pub fn finish<T: OperationsTable>(tx: &Write<'_>, id: OperationId) -> Result<()> {
    let table = T::TABLE;
    tx.execute(&format!("DELETE FROM {table} WHERE id=?1"), [id])?;
    Ok(())
}

#[cfg(test)]
mod tests;
