//! Packing: the sweep moves the history entries of each day that has left
//! the resume window out of their rows into blocks, one write for each
//! space, class and day.
use anyhow::Result;
use rusqlite::{Connection, params};
use serde_bytes::ByteBuf;
use shoal_protocol::time::UnixTime;

use super::{
    EntryClass, RESUME_WINDOW,
    blocks::{self, Packed, Stream},
    bodies,
    read::{self, Kept},
};
use crate::Store;

/// The classes whose entries are packed. A state entry is not: it goes
/// once a snapshot holds it.
const PACKED: [EntryClass; 3] = [EntryClass::Journal, EntryClass::Edit, EntryClass::Usage];

const DAY: i64 = 24 * 60 * 60;

/// The bytes a block's entries take, as [`Packed::encoded_size`] counts
/// them, before a day's next entry starts another. A smaller block costs a
/// read of a few entries less to decompress; a larger one compresses little
/// better.
pub(super) const FILLED_AT: usize = 4 << 20;

/// The entries of one stream on one UTC day, which one write packs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Day {
    pub stream: Stream,
    /// The day's number since the epoch.
    pub number: i64,
}

impl Day {
    fn start(&self) -> UnixTime {
        UnixTime::from_seconds(self.number * DAY)
    }

    fn end(&self) -> UnixTime {
        UnixTime::from_seconds((self.number + 1) * DAY)
    }

    /// The values [`OF_DAY`] binds.
    fn bound(&self) -> impl rusqlite::Params + '_ {
        (
            &self.stream.space,
            self.stream.class,
            self.start(),
            self.end(),
        )
    }
}

/// Pack every day of history that has wholly left the resume window at
/// `now`, each space's, class's and day's entries in a write of their own.
pub async fn pack(store: &Store, now: UnixTime) -> Result<()> {
    let before = packed_before(now);
    let days = store.read_log(move |db| days(db, before)).await?;
    for day in days {
        store.write(move |tx| pack_day(tx, &day)).await?;
    }
    Ok(())
}

/// [`pack`] in `db`'s transaction, as a migration that moves history into
/// the log packs it.
pub(crate) fn pack_all(db: &Connection, now: UnixTime) -> Result<()> {
    for day in days(db, packed_before(now))? {
        pack_day(db, &day)?;
    }
    Ok(())
}

/// Where packing stops at `now`: the start of the day that the resume
/// window begins in, so the sweep packs only whole days, each once.
pub(super) fn packed_before(now: UnixTime) -> UnixTime {
    let window = (now - RESUME_WINDOW).seconds();
    UnixTime::from_seconds(window.div_euclid(DAY) * DAY)
}

/// `entries`, in sequence order, split into blocks: each takes entries
/// until the next would take it past [`FILLED_AT`], and at least one.
pub(super) fn split(entries: Vec<Packed>) -> Vec<Vec<Packed>> {
    let mut blocks: Vec<Vec<Packed>> = Vec::new();
    let mut filled = 0;
    for entry in entries {
        let size = entry.encoded_size();
        match blocks.last_mut() {
            Some(block) if filled + size <= FILLED_AT => block.push(entry),
            _ => {
                filled = 0;
                blocks.push(vec![entry]);
            }
        }
        filled += size;
    }
    blocks
}

/// The days of packed classes before `before` whose entries rows keep.
fn days(db: &Connection, before: UnixTime) -> Result<Vec<Day>> {
    let mut statement = db.prepare_cached(&format!(
        "SELECT DISTINCT space, at/{DAY} FROM log WHERE class=?1 AND at<?2"
    ))?;
    let mut days = Vec::new();
    for class in PACKED {
        let rows = statement.query_map(params![class, before], |row| {
            Ok(Day {
                stream: Stream {
                    space: row.get(0)?,
                    class,
                },
                number: row.get(1)?,
            })
        })?;
        days.extend(rows.collect::<rusqlite::Result<Vec<_>>>()?);
    }
    Ok(days)
}

/// Move `day`'s entries out of their rows into blocks.
fn pack_day(tx: &Connection, day: &Day) -> Result<()> {
    for block in split(entries_of(tx, day)?) {
        blocks::insert(tx, &day.stream, &block)?;
    }
    delete_rows_of(tx, day)
}

/// Delete the rows of `day`'s entries, which its blocks now keep.
fn delete_rows_of(tx: &Connection, day: &Day) -> Result<()> {
    tx.execute(&format!("DELETE FROM log WHERE {OF_DAY}"), day.bound())?;
    Ok(())
}

/// The condition that a row is of the day [`Day::bound`] binds.
const OF_DAY: &str = "space IS ?1 AND class=?2 AND at>=?3 AND at<?4";

/// `day`'s entries that rows keep, in sequence order, as a block keeps
/// them.
fn entries_of(db: &Connection, day: &Day) -> Result<Vec<Packed>> {
    let mut statement = db.prepare_cached(&format!(
        "SELECT {},body FROM log WHERE {OF_DAY} ORDER BY sequence",
        read::HEADER_COLUMNS
    ))?;
    let rows = statement.query_map(day.bound(), read::found_row)?;
    let mut entries = Vec::new();
    for found in rows {
        let found = found?;
        let Some(Kept::Row(stored)) = found.body else {
            anyhow::bail!("history entry {} has no body", found.header.sequence);
        };
        let body = bodies::decode(db, &found.header, stored)?;
        entries.push(Packed {
            sequence: found.header.sequence,
            at: found.header.at,
            kind: found.header.kind,
            key: found.header.key,
            thread: found.header.thread,
            body: ByteBuf::from(body),
        });
    }
    Ok(entries)
}

#[cfg(test)]
pub(super) mod tests;
