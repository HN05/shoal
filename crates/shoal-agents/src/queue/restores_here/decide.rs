use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::queue::restore_here::{Declined, RestoreHere};
use shoal_protocol::sessions::Origin;
use shoal_store::State;
use shoal_store::agent_queue::EntryState;
use shoal_terminal::sessions::OriginExt as _;

use crate::execution::recovery::SavedValue;
use crate::queue::store::record::{self, StoredQueued};

/// What Shoal's records hold of an execution whose place offers to carry
/// out its agent's restore.
#[derive(Debug, Default)]
pub(super) struct Recorded {
    /// The execution's own record, which lasts until its end is recorded.
    pub(super) running: bool,
    pub(super) saved: Option<Saved>,
    pub(super) restore: Option<Restore>,
}

/// The agent the execution saved.
#[derive(Debug)]
pub(super) struct Saved {
    pub(super) space: SpaceId,
    /// Where it ran.
    pub(super) origin: Option<Origin>,
    /// A restore other than the queue's holds it.
    pub(super) claimed: bool,
}

/// The agent queue's restore of the saved agent.
#[derive(Debug)]
pub(super) struct Restore {
    pub(super) entry: QueueEntryId,
    pub(super) queued: bool,
    /// The daemon would start it in a new place, as no wrapper waits for it.
    pub(super) started_here: bool,
}

impl Recorded {
    pub(super) fn read(state: &State, execution: &ExecutionId) -> Self {
        let saved = crate::saved_agents::rows::of_execution(state, execution);
        let restore = shoal_store::agent_queue::of_execution(state, execution);
        Self {
            running: shoal_store::executions::get(state, execution).is_some(),
            saved: saved.map(|(space, entry)| Saved {
                space,
                origin: match entry.value {
                    SavedValue::Stopped(record) => record.origin,
                    SavedValue::LastSession(last) => last.origin,
                    SavedValue::Command(_) => None,
                },
                claimed: entry.claimed,
            }),
            restore: restore.map(|entry| Restore {
                entry: entry.id.clone(),
                queued: entry.state == EntryState::Queued,
                started_here: matches!(record::get(state, &entry.id),
                    Some(StoredQueued::Restore(restore)) if restore.env.is_some()),
            }),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Decision {
    /// The place carries out the queued restore `entry` of the agent of
    /// `space` once admission starts it.
    Carry {
        space: SpaceId,
        entry: QueueEntryId,
    },
    Answer(RestoreHere),
}

/// Whether `place` carries out the restore of the agent `recorded`: only
/// the place the agent ran in, and only a restore the agent queue holds for
/// the daemon to start, so a stop that leaves the agent for `shoal resume`
/// keeps it stopped and another place's restore runs once.
pub(super) fn restore_here(recorded: &Recorded, place: &Origin) -> Decision {
    let Some(saved) = &recorded.saved else {
        return Decision::Answer(match recorded.running {
            true => RestoreHere::Pending,
            false => RestoreHere::Declined {
                reason: Declined::Gone,
                space: None,
            },
        });
    };
    let declined = |reason| {
        Decision::Answer(RestoreHere::Declined {
            reason,
            space: Some(saved.space.clone()),
        })
    };
    if !saved
        .origin
        .as_ref()
        .is_some_and(|ran| ran.same_place(place))
        || saved.claimed
    {
        return declined(Declined::Elsewhere);
    }
    match &recorded.restore {
        None if recorded.running => Decision::Answer(RestoreHere::Pending),
        None => declined(Declined::Stopped),
        Some(restore) if restore.queued && restore.started_here => Decision::Carry {
            space: saved.space.clone(),
            entry: restore.entry.clone(),
        },
        // The worker that restarted the server returns it to the queue for
        // the place, which may ask first.
        Some(restore) if restore.started_here => Decision::Answer(RestoreHere::Pending),
        Some(_) => declined(Declined::Elsewhere),
    }
}

#[cfg(test)]
mod tests;
