//! Whether a space's agent is asleep: Shoal stopped it and queued its restore
//! on its own. The restore the daemon starts keeps why and what wakes it; a
//! waiting wrapper's restore reads both from the agent's recorded stop.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use shoal_store::Write;

use super::stopped::{UNKNOWN_STOP, WAKES_IN_QUEUE};
use crate::model::Asleep;
use crate::state::QueueKind;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::space_ids::SpaceId;

/// Why the agent of the space `id` is asleep and what wakes it, while a
/// restore Shoal queued on its own waits for it, with recovery's healthy
/// `readings` on or off.
pub fn current(db: &Connection, id: &SpaceId, readings: bool) -> Result<Option<Asleep>> {
    type Found = (Option<String>, Option<String>, Option<ExecutionId>);
    let found: Option<Found> = db
        .prepare_cached(
            "SELECT record,execution_id FROM agent_queue
             WHERE space_id=?1 AND kind=?2 AND automatic ORDER BY seq LIMIT 1",
        )?
        .query_row(params![id, QueueKind::Restore], |row| {
            let record = super::store::record::of(row)?;
            Ok((record.stop_reason, record.wakes_when, row.get(1)?))
        })
        .optional()?;
    let Some((reason, wakes_when, execution)) = found else {
        return Ok(None);
    };
    let stop = match &execution {
        Some(execution) => crate::control::stops::get(db, execution)?,
        None => None,
    };
    let reason = reason.or_else(|| Some(stop.as_ref()?.reason.clone()));
    let wakes_when = wakes_when.or_else(|| Some(stop?.resumes_when));
    let asleep = Asleep {
        reason: reason.unwrap_or_else(|| UNKNOWN_STOP.to_owned()),
        wakes_when: wakes_when.unwrap_or_else(|| WAKES_IN_QUEUE.to_owned()),
        keeps: Vec::new(),
        held_by: None,
    };
    // A kill the store did not count still names the OOM killer as the reason.
    let uncounted = (asleep.reason == crate::execution::recovery::OOM_REASON)
        .then(crate::oom_kills::OomKills::uncounted);
    Ok(Some(match crate::oom_kills::get(db, id)?.or(uncounted) {
        Some(kills) => kills.asleep(asleep, crate::time::UnixTime::now(), readings),
        None => asleep,
    }))
}

/// The entry of the restore [`current`] describes, with the execution it
/// restores, once it names one.
pub fn restore(db: &Connection, id: &SpaceId) -> Result<Option<(QueueEntryId, ExecutionId)>> {
    let found: Option<(QueueEntryId, Option<ExecutionId>)> = db
        .prepare_cached(
            "SELECT id,execution_id FROM agent_queue
             WHERE space_id=?1 AND kind=?2 AND automatic ORDER BY seq LIMIT 1",
        )?
        .query_row(params![id, QueueKind::Restore], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    Ok(found.and_then(|(entry, execution)| Some((entry, execution?))))
}

/// Wake the agent of the space `id` if it is asleep: the restores Shoal
/// queued on its own for it wait only for their turn in the agent queue, as
/// after `shoal resume`, without withdrawing a completion.
pub fn wake(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    db.execute(
        "UPDATE agent_queue SET automatic=0 WHERE space_id=?1 AND kind=?2 AND automatic",
        params![id, QueueKind::Restore],
    )?;
    Ok(())
}
