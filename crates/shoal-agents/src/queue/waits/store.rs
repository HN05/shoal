//! The recorded waits of the entries admission started, kept as long as
//! the records of runs keep every run.
use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_protocol::{placement::snapshot::DEMAND_WINDOW, time::UnixTime};
use shoal_store::Write;
use shoal_store::records::Json;

use super::{QueueWait, Started};

shoal_store::stored_record! {
    /// What an entry waited for until admission started it.
    pub WaitRecord(QueueWait) in queue_waits.record;
    schema = crate::SCHEMA;
    samples = tests::waits();
}

/// Record that admission started the entries of `waits` at `at`, and
/// forget the waits of entries started before the window the
/// records of runs keep every run of.
pub fn record_waits(
    tx: &Write<'_>,
    at: UnixTime,
    waits: impl IntoIterator<Item = QueueWait>,
) -> Result<()> {
    let mut insert =
        tx.prepare_cached("INSERT INTO queue_waits(started_at,record) VALUES (?1,?2)")?;
    for wait in waits {
        insert.execute(params![at, Json::<WaitRecord>::new(wait)])?;
    }
    tx.execute(
        "DELETE FROM queue_waits WHERE started_at<?1",
        [at - DEMAND_WINDOW],
    )?;
    Ok(())
}

/// The waits of the entries started since `since`, the earliest first.
pub fn waits_since(db: &Connection, since: UnixTime) -> Result<Vec<Started>> {
    let mut statement = db.prepare(
        "SELECT started_at, record FROM queue_waits WHERE started_at>=?1
         ORDER BY started_at, rowid",
    )?;
    let rows = statement.query_map([since], |row| {
        Ok(Started {
            at: row.get(0)?,
            wait: row.get::<_, Json<WaitRecord>>(1)?.into_inner(),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
