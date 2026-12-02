//! Whether a space's agent is asleep: Shoal stopped it and queued its restore
//! on its own. The restore the daemon starts keeps why and what wakes it; a
//! waiting wrapper's restore reads both from the agent's recorded stop.
use anyhow::Result;
use rusqlite::Connection;
use shoal_store::Write;
use shoal_store::among::Among;
use std::collections::{HashMap, HashSet};

use super::stopped::{UNKNOWN_STOP, WAKES_IN_QUEUE};
use super::store::QueuedRestore;
use super::store::record::{StoredEntry, StoredQueued};
use crate::model::Asleep;
use crate::model::Protection;
use crate::oom_kills::OomKills;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::space_ids::SpaceId;

/// Why the agent of the space `id` is asleep and what wakes it, while a
/// restore Shoal queued on its own waits for it, with recovery's healthy
/// `readings` on or off.
pub fn current(db: &Connection, id: &SpaceId, readings: bool) -> Result<Option<Asleep>> {
    Ok(among(db, &Among::new([id]), readings)?.remove(id))
}

/// What [`current`] says of each space `among` covers whose agent is asleep.
pub fn among(db: &Connection, among: &Among, readings: bool) -> Result<HashMap<SpaceId, Asleep>> {
    let restores = automatic_restores(db, among)?;
    let executions: Vec<ExecutionId> = (restores.iter())
        .map(|queued| queued.execution.clone())
        .collect();
    let mut stops = crate::control::stops::of_executions(db, &executions)?;
    let kills = crate::oom_kills::among(db, among)?;
    let now = crate::time::UnixTime::now();
    Ok((restores.into_iter())
        .map(|queued| {
            let stop = stops.remove(&queued.execution);
            let kills = kills.get(&queued.space).copied();
            let space = queued.space.clone();
            (
                space,
                described(queued.restore.entry, stop, kills, now, readings),
            )
        })
        .collect())
}

/// Why the agent a restore's `entry` restores is asleep and what wakes it
/// at `now`: from the agent's recorded `stop` where the entry lacks them,
/// and named by the `kills` counted of it.
fn described(
    entry: StoredEntry,
    stop: Option<Protection>,
    kills: Option<OomKills>,
    now: crate::time::UnixTime,
    readings: bool,
) -> Asleep {
    let (reason, wakes_when) = (entry.stop_reason, entry.wakes_when);
    let reason = reason.or_else(|| Some(stop.as_ref()?.reason.clone()));
    let wakes_when = wakes_when.or_else(|| Some(stop?.resumes_when));
    let asleep = Asleep {
        reason: reason.unwrap_or_else(|| UNKNOWN_STOP.to_owned()),
        wakes_when: wakes_when.unwrap_or_else(|| WAKES_IN_QUEUE.to_owned()),
        keeps: Vec::new(),
        held_by: None,
    };
    // A kill the store did not count still names the OOM killer as the reason.
    let uncounted =
        (asleep.reason == crate::execution::recovery::OOM_REASON).then(|| OomKills::uncounted(now));
    match kills.or(uncounted) {
        Some(kills) => kills.asleep(asleep, now, readings),
        None => asleep,
    }
}

/// The first restore of the space `id` that Shoal queued on its own.
fn automatic_restore(db: &Connection, id: &SpaceId) -> Result<Option<QueuedRestore>> {
    Ok(automatic_restores(db, &Among::new([id]))?
        .into_iter()
        .next())
}

/// The first restore Shoal queued on its own of each space `among` covers.
fn automatic_restores(db: &Connection, among: &Among) -> Result<Vec<QueuedRestore>> {
    let mut spaces: HashSet<&SpaceId> = among.ids().iter().collect();
    Ok((super::store::restores(db)?.into_iter())
        .filter(|queued| queued.restore.automatic && spaces.remove(&queued.space))
        .collect())
}

/// The entry of the restore [`current`] describes, with the execution it
/// restores, once it names one.
pub fn restore(db: &Connection, id: &SpaceId) -> Result<Option<(QueueEntryId, ExecutionId)>> {
    Ok(automatic_restore(db, id)?.map(|queued| (queued.id, queued.execution)))
}

/// Wake the agent of the space `id` if it is asleep: the restores Shoal
/// queued on its own for it wait only for their turn in the agent queue, as
/// after `shoal resume`, without withdrawing a completion.
pub fn wake(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    let asleep = (super::store::restores(db)?.into_iter())
        .filter(|queued| queued.space == *id && queued.restore.automatic);
    for queued in asleep {
        super::store::record::update_queued(db, &queued.id, |kept| {
            if let StoredQueued::Restore(restore) = kept {
                restore.automatic = false;
            }
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
