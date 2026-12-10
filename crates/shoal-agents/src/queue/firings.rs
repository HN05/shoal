//! The launches a trigger's firings made, which the trigger finds by the
//! firing after a restart, as `docs/design/runner.md` (A firing's launch
//! is found again) says.
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::{firing_ids::FiringId, space_ids::SpaceId};
use shoal_store::{Read, State};

use super::failures::stored::FailedLaunchKind;
use super::store::plans::StoredSource;
use super::store::record::{self, JOINED, StoredQueued};
use crate::state::QueueKind;
use crate::time::UnixTime;

/// The space whose agent the launch from `firing` starts: a launch the
/// queue holds, one whose agent failed to start, or one that started its
/// agent, while the queue keeps that at `now`.
pub(super) fn space(read: &Read<'_>, firing: &FiringId, now: UnixTime) -> Result<Option<SpaceId>> {
    if let Some(space) = queued(read, firing)? {
        return Ok(Some(space));
    }
    if let Some(space) = failed(read.state(), firing) {
        return Ok(Some(space));
    }
    Ok(super::started::of_firing(read.state(), firing, now))
}

/// The space of the queue's launch from `firing`, waiting or starting.
fn queued(db: &Connection, firing: &FiringId) -> Result<Option<SpaceId>> {
    let mut statement = db.prepare_cached(&format!(
        "SELECT q.space_id,e.record FROM {JOINED} WHERE q.kind=?1"
    ))?;
    let rows = statement.query_map([QueueKind::Launch], |row| {
        Ok((row.get::<_, Option<SpaceId>>(0)?, record::queued(row)?))
    })?;
    for row in rows {
        let (space, queued) = row?;
        if let StoredQueued::Launch(launch) = queued
            && from_firing(launch.source.as_ref(), firing)
        {
            return Ok(space);
        }
    }
    Ok(None)
}

/// The space of the launch from `firing` whose agent failed to start.
fn failed(state: &State, firing: &FiringId) -> Option<SpaceId> {
    (state.all::<FailedLaunchKind>())
        .find(|failed| from_firing(failed.source.as_ref(), firing))
        .map(|failed| failed.space_id.clone())
}

/// Whether `source` names `firing`.
fn from_firing(source: Option<&StoredSource>, firing: &FiringId) -> bool {
    source.and_then(StoredSource::firing) == Some(firing)
}

#[cfg(test)]
mod tests;
