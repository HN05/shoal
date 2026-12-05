//! The checks a test build makes after each commit that changes records:
//! the indexes kept up to date match indexes built from scratch, and a
//! replay of the log from the latest snapshot matches the live state.
use anyhow::{Result, bail};
use rusqlite::Connection;

use super::State;
use super::load::{self, Unknown};
use crate::store::Live;

/// Check `state`, which a commit in `tx` leaves, against its indexes built
/// from scratch and against a replay of the log.
pub(crate) fn after_commit(tx: &Connection, state: &State, live: &Live) -> Result<()> {
    for records in state.kinds() {
        if let Some(index) = records.index_differing(&records.rebuilt()) {
            bail!(
                "the index {index} of {} differs from the one built from its records",
                records.info.name()
            );
        }
    }
    let replayed = load::load(tx, live.kinds(), Unknown::Skip)?;
    if let Some(difference) = difference(state, &replayed)? {
        bail!("a replay of the log differs from the live state: {difference}");
    }
    Ok(())
}

/// The first record that `live` and `replayed` hold differently.
pub(crate) fn difference(live: &State, replayed: &State) -> Result<Option<String>> {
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
