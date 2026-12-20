//! Rebuilding live state from what the store keeps: the latest snapshot,
//! then the state entries of the log after it, replayed without decoding
//! their records' shapes.
use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use rusqlite::Connection;

use super::State;
use crate::kinds::{Key, KindInfo};
use crate::log::{self, EntryClass, Query, Sequence};
use crate::snapshots;

/// The entries one read of the tail returns.
const PAGE: u32 = 1000;

/// The records the store keeps, as MessagePack, by kind and key.
pub(crate) struct Kept {
    /// The last entry of the log.
    pub sequence: Sequence,
    /// The kinds the latest snapshot holds, with the version of each
    /// kind's schema that wrote it.
    pub versions: BTreeMap<String, i64>,
    pub records: BTreeMap<String, BTreeMap<Key, Vec<u8>>>,
}

/// What a load does with the records of a kind it does not know.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unknown {
    /// Refuse them: the store would lose them.
    Refuse,
    /// Leave them out, as a write on a test's own connection does, which
    /// knows only core's kinds.
    #[cfg(any(test, feature = "test-support"))]
    Skip,
}

/// The records `db` keeps: its latest snapshot's, with each state entry
/// after it applied.
pub(crate) fn kept(db: &Connection) -> Result<Kept> {
    let snapshot = snapshots::latest(db)?;
    let mut kept = Kept {
        sequence: log::last_sequence(db)?,
        versions: BTreeMap::new(),
        records: BTreeMap::new(),
    };
    let mut after = Sequence::START;
    if let Some(snapshot) = snapshot {
        after = snapshot.sequence;
        for kind in snapshot.kinds {
            kept.versions.insert(kind.kind.clone(), kind.version);
            kept.records
                .insert(kind.kind, kind.records.into_iter().collect());
        }
    }
    replay(db, after, &mut kept)?;
    Ok(kept)
}

/// Apply each state entry of `db` after `after` to `kept`.
fn replay(db: &Connection, after: Sequence, kept: &mut Kept) -> Result<()> {
    each_state_entry(db, after, |kind, key, body| {
        let records = kept.records.entry(kind.to_owned()).or_default();
        match body {
            Some(body) => records.insert(key, body),
            None => records.remove(&key),
        };
    })
}

/// The record each of some state entries leaves, by kind and key: its
/// body, or none for a removal.
#[cfg(any(test, feature = "test-support"))]
pub(crate) type Changes = BTreeMap<String, BTreeMap<Key, Option<Vec<u8>>>>;

/// The records the state entries of `db` after `after` leave.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn changes_after(db: &Connection, after: Sequence) -> Result<Changes> {
    let mut changes = Changes::new();
    each_state_entry(db, after, |kind, key, body| {
        changes
            .entry(kind.to_owned())
            .or_default()
            .insert(key, body);
    })?;
    Ok(changes)
}

/// Pass each state entry of `db` after `after` to `apply`, oldest first,
/// as its record's kind, key and body, none for a removal.
fn each_state_entry(
    db: &Connection,
    mut after: Sequence,
    mut apply: impl FnMut(&str, Key, Option<Vec<u8>>),
) -> Result<()> {
    loop {
        let query = Query {
            class: Some(EntryClass::State),
            ..Query::after(after, PAGE)
        };
        let entries = log::entries(db, &query)?;
        let Some(last) = entries.last() else {
            return Ok(());
        };
        after = last.header.sequence;
        for entry in entries {
            let header = &entry.header;
            let (Some(kind), Some(key)) = (&header.kind, &header.key) else {
                bail!("state entry {} names no record", header.sequence);
            };
            let body = entry.body.map(|body| body.into_bytes());
            apply(kind, Key::new(key.as_str()), body);
        }
    }
}

/// The state that `kept` holds, of `kinds`, decoded into their types.
pub(crate) fn decoded(
    kept: Kept,
    kinds: &[&'static dyn KindInfo],
    unknown: Unknown,
) -> Result<State> {
    let mut state = State::empty(kinds).at(kept.sequence);
    for (kind, records) in kept.records {
        let Some(info) = kinds.iter().find(|info| info.name() == kind) else {
            match (unknown, records.is_empty()) {
                (Unknown::Refuse, false) => bail!(
                    "the store keeps records of kind {kind}, which this Shoal version lacks: \
                     a newer version wrote them"
                ),
                _ => continue,
            }
        };
        let target = state.kind_mut(*info);
        for (key, body) in records {
            let record = (info.decode(&body)).with_context(|| format!("load {kind} {key}"))?;
            target.insert(record);
        }
    }
    Ok(state)
}

/// The state `db` keeps, of `kinds`.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn load(
    db: &Connection,
    kinds: &[&'static dyn KindInfo],
    unknown: Unknown,
) -> Result<State> {
    decoded(kept(db)?, kinds, unknown)
}
