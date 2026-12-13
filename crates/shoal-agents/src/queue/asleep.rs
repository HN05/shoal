//! Whether a space's agent is asleep: Shoal stopped it and queued its restore
//! on its own. The restore the daemon starts keeps its cause; a waiting
//! wrapper's restore reads it from the agent's recorded stop.
use anyhow::Result;
use shoal_store::among::Among;
use shoal_store::{State, Write};
use std::collections::{HashMap, HashSet};

use super::store::QueuedRestore;
use super::store::record::{StoredEntry, StoredQueued};
use crate::model::Asleep;
use crate::model::Protection;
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
    among(state, &Among::new([id]), readings, now).remove(id)
}

/// What [`current`] says of each space `among` covers whose agent is asleep.
pub fn among(
    state: &State,
    among: &Among,
    readings: bool,
    now: crate::time::UnixTime,
) -> HashMap<SpaceId, Asleep> {
    let restores = automatic_restores(state, among);
    let executions: Vec<ExecutionId> = (restores.iter())
        .map(|queued| queued.execution.clone())
        .collect();
    let mut stops = crate::control::stops::of_executions(state, &executions);
    let kills = crate::oom_kills::among(state, among);
    (restores.into_iter())
        .map(|queued| {
            let stop = stops.remove(&queued.execution);
            let kills = kills.get(&queued.space).copied();
            let space = queued.space.clone();
            (
                space,
                described(queued.restore.entry, stop, kills, now, readings),
            )
        })
        .collect()
}

/// Why the agent a restore's `entry` restores is asleep at `now`: from the
/// agent's recorded `stop` where the entry lacks its cause, and named by the
/// `kills` counted of it.
fn described(
    entry: StoredEntry,
    stop: Option<Protection>,
    kills: Option<OomKills>,
    now: crate::time::UnixTime,
    readings: bool,
) -> Asleep {
    let (cause, between_turns) = match (entry.cause, stop) {
        (Some(cause), _) => (cause, entry.between_turns),
        (None, Some(stop)) => (stop.cause, stop.between_turns),
        (None, None) => (EndCause::Unknown, false),
    };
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

/// The first restore of the space `id` that Shoal queued on its own.
fn automatic_restore(state: &State, id: &SpaceId) -> Option<QueuedRestore> {
    automatic_restores(state, &Among::new([id]))
        .into_iter()
        .next()
}

/// The first restore Shoal queued on its own of each space `among` covers.
fn automatic_restores(state: &State, among: &Among) -> Vec<QueuedRestore> {
    let mut spaces: HashSet<&SpaceId> = among.ids().iter().collect();
    (super::store::restores(state).into_iter())
        .filter(|queued| queued.restore.automatic && spaces.remove(&queued.space))
        .collect()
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
    let asleep = (super::store::restores(&db.state()).into_iter())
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
