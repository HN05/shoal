//! Whether a space's agent is asleep: Shoal stopped it and queued its restore
//! on its own. The restore the daemon starts keeps its cause; a waiting
//! wrapper's restore reads it from the agent's recorded stop.
use anyhow::Result;
use shoal_store::among::Among;
use shoal_store::{State, Write};
use std::collections::HashMap;

use super::store::QueuedRestore;
use super::store::record::StoredQueued;
use crate::model::Asleep;
use crate::oom_kills::OomKills;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_ends::EndCause;

/// Why the agent of the space `id` is asleep, while a restore Shoal queued on
/// its own waits for it, with recovery's healthy `readings` on or off.
pub fn current(
    state: &State,
    id: &SpaceId,
    readings: bool,
    now: crate::time::UnixTime,
) -> Option<Asleep> {
    let queued = automatic_restore(state, id)?;
    let kills = crate::oom_kills::get(state, id);
    Some(described(stopped(state, &queued), kills, now, readings))
}

/// Whether the agent of the space `id` sleeps between turns until an update
/// or a message wakes it. A space that was blocked waits instead for
/// nothing to block it.
pub(crate) fn between_turns(state: &State, id: &SpaceId) -> bool {
    automatic_restore(state, id).is_some_and(|queued| {
        let (cause, between_turns) = stopped(state, &queued);
        between_turns && cause != EndCause::Blocked
    })
}

/// What [`current`] says of each space `among` covers whose agent is asleep.
pub fn among(
    state: &State,
    among: &Among,
    readings: bool,
    now: crate::time::UnixTime,
) -> HashMap<SpaceId, Asleep> {
    among
        .ids()
        .iter()
        .filter_map(|id| Some((id.clone(), current(state, id, readings, now)?)))
        .collect()
}

/// Why an agent that stopped for `cause`, between turns or not, is asleep
/// at `now`, named by the `kills` counted of it.
fn described(
    (cause, between_turns): (EndCause, bool),
    kills: Option<OomKills>,
    now: crate::time::UnixTime,
    readings: bool,
) -> Asleep {
    let asleep = Asleep {
        readings,
        ..Asleep::new(cause, between_turns)
    };
    // A kill the store did not count still names the OOM killer.
    let uncounted = (asleep.cause == EndCause::OomKill).then(|| OomKills::uncounted(now));
    match kills.or(uncounted) {
        Some(kills) => kills.asleep(asleep, now),
        None => asleep,
    }
}

/// Why the agent that `queued` restores stopped, and whether between turns:
/// from its entry, else from the agent's recorded stop, else from what the
/// agent saved, which outlasts its wrapper's execution and the stop with it.
fn stopped(state: &State, queued: &QueuedRestore) -> (EndCause, bool) {
    let entry = &queued.restore.entry;
    if let Some(cause) = &entry.cause {
        return (cause.clone(), entry.between_turns);
    }
    if let Some(stop) = crate::control::stops::get(state, &queued.execution) {
        return (stop.cause, stop.between_turns);
    }
    match super::stopped::saved_record(state, &queued.execution) {
        Some(record) => {
            let asleep = super::stopped::asleep(&record);
            (asleep.cause, asleep.between_turns)
        }
        None => (EndCause::Unknown, false),
    }
}

/// The first restore of the space `id` that Shoal queued on its own.
fn automatic_restore(state: &State, id: &SpaceId) -> Option<QueuedRestore> {
    super::store::restores_in(state, id).find(|queued| queued.restore.automatic)
}

/// The entry of the restore [`current`] describes, with the execution it
/// restores, once it names one.
pub fn restore(state: &State, id: &SpaceId) -> Option<(QueueEntryId, ExecutionId)> {
    automatic_restore(state, id).map(|queued| (queued.id, queued.execution))
}

/// Wake the agent of the space `id` if it is asleep: the restores Shoal
/// queued on its own for it wait only for their turn in the agent queue, as
/// after `shoal resume`, without withdrawing a completion.
pub fn wake(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    let state = db.state();
    let asleep = super::store::restores_in(&state, id).filter(|queued| queued.restore.automatic);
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
pub(crate) mod tests;
