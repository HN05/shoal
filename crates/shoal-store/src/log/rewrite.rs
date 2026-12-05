//! A migration's rewrite of what a class's entries say, when the shape of a
//! kind of body changes: each body decoded as a dynamic value, changed, and
//! stored again where the log keeps it, in its row or its block.
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde_bytes::ByteBuf;
use serde_json::Value;

use super::{
    Body, EntryClass,
    blocks::{self, Packed},
    bodies,
    read::{self, Kept},
};

/// Store again each body of `class` that `change` changes. `change` takes
/// an entry's kind and its body as JSON, and returns the new body, or none
/// to leave the entry as it is.
pub(crate) fn rewrite(
    db: &Connection,
    class: EntryClass,
    mut change: impl FnMut(Option<&str>, Value) -> Result<Option<Value>>,
) -> Result<()> {
    rewrite_rows(db, class, &mut change)?;
    rewrite_blocks(db, class, &mut change)
}

fn rewrite_rows(
    db: &Connection,
    class: EntryClass,
    change: &mut impl FnMut(Option<&str>, Value) -> Result<Option<Value>>,
) -> Result<()> {
    let found = {
        let mut statement = db.prepare(&format!(
            "SELECT {},body FROM log WHERE class=?1 AND body IS NOT NULL ORDER BY sequence",
            read::HEADER_COLUMNS
        ))?;
        let rows = statement.query_map([class], read::found_row)?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for found in found {
        let Some(Kept::Row(stored)) = found.body else {
            continue;
        };
        let body = Body(bodies::decode(db, &found.header, stored)?);
        let sequence = found.header.sequence;
        let changed = change(found.header.kind.as_deref(), body.json()?)
            .with_context(|| format!("rewrite change log entry {sequence}"))?;
        let Some(changed) = changed else {
            continue;
        };
        let stored = bodies::encode(class, &changed)?;
        db.execute(
            "UPDATE log SET dictionary=?2,compressed=?3,body=?4 WHERE sequence=?1",
            params![sequence, stored.dictionary, stored.compressed, stored.bytes],
        )?;
    }
    Ok(())
}

fn rewrite_blocks(
    db: &Connection,
    class: EntryClass,
    change: &mut impl FnMut(Option<&str>, Value) -> Result<Option<Value>>,
) -> Result<()> {
    let ids = {
        let mut statement = db.prepare("SELECT id FROM log_blocks WHERE class=?1 ORDER BY id")?;
        let rows = statement.query_map([class], |row| row.get::<_, i64>(0))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for id in ids {
        let block = blocks::load(db, id)?;
        let mut entries = block.unpack(db)?;
        let mut changed_any = false;
        for entry in &mut entries {
            if let Some(changed) = changed(entry, change)? {
                entry.body = ByteBuf::from(changed);
                changed_any = true;
            }
        }
        if changed_any {
            blocks::rewrite(db, &block, &entries)?;
        }
    }
    Ok(())
}

/// The MessagePack of `entry`'s body once `change` changes it; none when
/// it leaves the body as it is.
fn changed(
    entry: &Packed,
    change: &mut impl FnMut(Option<&str>, Value) -> Result<Option<Value>>,
) -> Result<Option<Vec<u8>>> {
    let body = Body(entry.body.to_vec()).json()?;
    let changed = change(entry.kind.as_deref(), body)
        .with_context(|| format!("rewrite change log entry {}", entry.sequence))?;
    changed
        .map(|value| rmp_serde::to_vec_named(&value).context("encode a rewritten body"))
        .transpose()
}

#[cfg(test)]
mod tests;
