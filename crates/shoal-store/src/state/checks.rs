//! The checks a test build makes of live state: after each commit that
//! changes records, and after each snapshot, the indexes kept up to date
//! match indexes built from scratch, and a replay of the log from the
//! latest snapshot matches the live state.
use std::collections::BTreeSet;

use anyhow::{Result, bail};
use rusqlite::Connection;

use super::State;
use super::load::{self, Unknown};
use crate::kinds::{Key, KindInfo};

/// Check `state`, which a commit in `tx` leaves on `base`: the indexes of
/// each kind it `touched`, and each record it touched or appended an entry
/// for against `base` with those entries applied. A store's first state is
/// a replay of the log, and [`after_snapshot`] checks each new snapshot, so
/// when `base` matched a replay of the log, `state` does too.
pub(crate) fn after_commit(
    tx: &Connection,
    base: &State,
    state: &State,
    touched: &BTreeSet<(&'static str, Key)>,
) -> Result<()> {
    let kinds: BTreeSet<&str> = touched.iter().map(|(kind, _)| *kind).collect();
    check_indexes(kinds.into_iter().filter_map(|kind| state.kind(kind)))?;
    let replayed = load::changes_after(tx, base.sequence())?;
    let appended = (replayed.iter())
        .flat_map(|(kind, records)| records.keys().map(move |key| (kind.as_str(), key)));
    let changed: BTreeSet<(&str, &Key)> = (touched.iter())
        .map(|(kind, key)| (*kind, key))
        .chain(appended)
        .collect();
    for (kind, key) in changed {
        let Some(info) = state.kind(kind).map(|records| records.info) else {
            continue;
        };
        let live = encoded(info, state, key)?;
        let replay = match replayed.get(kind).and_then(|records| records.get(key)) {
            Some(Some(body)) => Some(info.encode(&info.decode(body)?)?),
            Some(None) => None,
            None => encoded(info, base, key)?,
        };
        if let Some(difference) = differing(info, key, live, replay) {
            bail!("a replay of the log differs from the live state: {difference}");
        }
    }
    Ok(())
}

/// Check `state`, the live state once a snapshot was inserted in `tx`,
/// against its indexes built from scratch and against a replay of the log
/// from that snapshot, of `kinds`.
pub(crate) fn after_snapshot(
    tx: &Connection,
    state: &State,
    kinds: &[&'static dyn KindInfo],
) -> Result<()> {
    check_indexes(state.kinds())?;
    let replayed = load::load(tx, kinds, Unknown::Skip)?;
    if let Some(difference) = difference(state, &replayed)? {
        bail!("a replay of the log differs from the live state: {difference}");
    }
    Ok(())
}

fn check_indexes<'a>(kinds: impl Iterator<Item = &'a super::Records>) -> Result<()> {
    for records in kinds {
        if let Some(index) = records.index_differing(&records.rebuilt()) {
            bail!(
                "the index {index} of {} differs from the one built from its records",
                records.info.name()
            );
        }
    }
    Ok(())
}

/// The record of `info` under `key` that `state` holds, encoded.
fn encoded(info: &dyn KindInfo, state: &State, key: &Key) -> Result<Option<Vec<u8>>> {
    let record = state.kind(info.name()).and_then(|records| records.get(key));
    record.map(|record| info.encode(record)).transpose()
}

/// How the live and replayed encodings of `info`'s record `key` differ.
fn differing(
    info: &dyn KindInfo,
    key: &Key,
    live: Option<Vec<u8>>,
    replayed: Option<Vec<u8>>,
) -> Option<String> {
    let name = info.name();
    match (live, replayed) {
        (Some(_), None) => Some(format!("{name} {key} is missing")),
        (None, Some(_)) => Some(format!("{name} {key} is left over")),
        (Some(live), Some(replayed)) if live != replayed => Some(format!("{name} {key} differs")),
        _ => None,
    }
}

/// The first record that `live` and `replayed` hold differently.
fn difference(live: &State, replayed: &State) -> Result<Option<String>> {
    for records in live.kinds() {
        let info = records.info;
        let other = replayed.kind(info.name());
        for (key, record) in records.iter() {
            let found = other.and_then(|other| other.get(key));
            let Some(found) = found else {
                return Ok(Some(format!("{} {key} is missing", info.name())));
            };
            if info.encode(record)? != info.encode(found)? {
                return Ok(Some(format!("{} {key} differs", info.name())));
            }
        }
        let extra = (other.into_iter())
            .flat_map(|other| other.iter())
            .find(|(key, _)| records.get(key).is_none());
        if let Some((key, _)) = extra {
            return Ok(Some(format!("{} {key} is left over", info.name())));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests;
