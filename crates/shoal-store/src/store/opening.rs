//! Opening the store on its thread: migrating every schema, then
//! rebuilding the live state from the latest snapshot and the log's tail,
//! migrating its records first when the snapshot is older than this build.
use anyhow::{Context, Result};
use rusqlite::{Connection, params};

use super::{Live, Taken};
use crate::kinds::KindInfo;
use crate::log::{EntryClass, Sequence};
use crate::schema::Schema;
use crate::snapshots;
use crate::state::load::{self, Unknown};

mod floor;

#[cfg(test)]
mod tests;

/// Migrate `db` to `schemas`, which start with core, and load its live
/// state.
pub(super) fn open(db: &mut Connection, schemas: &[&'static Schema]) -> Result<Live> {
    floor::check(db, schemas)?;
    crate::schema::migrate::migrate(db, schemas).context("migrate Shoal state database")?;
    // No records: they are decoded only once `load_live` migrated them.
    let unloaded = std::sync::Arc::new(Live::unloaded(&[&crate::CORE]));
    let write = crate::Write::begin_live(db, unloaded)?;
    (crate::log::dictionaries::insert_shipped(&write))
        .context("insert the change log's dictionaries")?;
    write.commit()?;
    load_live(db, schemas)
}

/// The live state of `schemas` that `db` keeps. An upgrade migrates the
/// records of the latest snapshot and the tail as MessagePack values
/// before decoding them, and writes the result as a new snapshot.
fn load_live(db: &mut Connection, schemas: &[&'static Schema]) -> Result<Live> {
    let kinds: Vec<&'static dyn KindInfo> = (schemas.iter())
        .flat_map(|schema| schema.kinds.iter().copied())
        .collect();
    let mut kept = load::kept(db)?;
    let stale =
        (kinds.iter()).any(|info| kept.versions.get(info.name()) != Some(&info.schema().version));
    crate::schema::records::migrate(&mut kept, &kinds)?;
    let state = load::decoded(kept, &kinds, Unknown::Refuse)?;
    let snapshot = match stale {
        true => {
            let built = snapshots::build(&state)?;
            let tx = db.transaction()?;
            snapshots::insert(&tx, &built)?;
            #[cfg(any(test, feature = "test-support"))]
            crate::state::checks::after_snapshot(&tx, &state, &kinds)?;
            tx.commit()?;
            Taken {
                sequence: built.sequence,
                bytes: built.bytes(),
            }
        }
        false => snapshots::taken(db)?,
    };
    let tail = tail_bytes(db, state.sequence())?;
    Ok(Live::new(schemas, state, snapshot, tail))
}

/// The bytes of the state entries after the latest snapshot, before
/// `end`, the log's last entry.
fn tail_bytes(db: &Connection, end: Sequence) -> Result<u64> {
    let bytes: i64 = db.query_row(
        "SELECT COALESCE(sum(length(body)), 0) FROM log WHERE class=?1 AND sequence<=?2
            AND sequence>COALESCE((SELECT max(sequence) FROM snapshots), 0)",
        params![EntryClass::State, end],
        |row| row.get(0),
    )?;
    Ok(bytes as u64)
}
