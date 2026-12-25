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

#[derive(Debug, Default)]
pub(super) struct Recorded {
    pub(super) running: bool,
    pub(super) saved: Option<Saved>,
    pub(super) restore: Option<Restore>,
}

#[derive(Debug)]
pub(super) struct Saved {
    pub(super) space: SpaceId,
    pub(super) origin: Option<Origin>,
    pub(super) claimed: bool,
}

#[derive(Debug)]
pub(super) struct Restore {
    pub(super) entry: QueueEntryId,
    pub(super) queued: bool,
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
    Carry { space: SpaceId, entry: QueueEntryId },
    Answer(RestoreHere),
}

/// Only the place the agent ran in carries it out, and only a restore the agent
/// queue holds for the daemon to start, so a stop that leaves the agent for
/// `shoal resume` keeps it stopped and another place's restore runs once.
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
