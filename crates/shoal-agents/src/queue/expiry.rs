//! Atomic expiry of starting queue entries and its reportable failures.
use shoal_store::Write;
use std::collections::HashSet;

use anyhow::Result;
use shoal_store::agent_queue::EntryState;

use super::store::record;
use crate::follow_ups::FollowUps;
use crate::state::QueueKind;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;

/// Why a launch that expired failed.
pub const ENDED: &str = "its launch ended before its agent started";

/// A start that expired without completing its handoff: a launch that its
/// recorded space keeps as failed, one that recorded none, by its name
/// alone, or a restore with its space's ID.
#[derive(Debug, PartialEq, Eq)]
pub enum FailedStart {
    KeptLaunch(SpaceId),
    UnopenedLaunch(SpaceName),
    UnstartedRestore(SpaceName, SpaceId),
}

/// End unheld, daemon-started entries older than `cutoff`: a launch stays
/// on its recorded space as failed, and anything else goes. Return
/// reportable failures, which the caller reports only once its transaction
/// commits, with the follow-ups of the launches that end.
pub fn expire_starts(
    tx: &Write<'_>,
    held: &HashSet<QueueEntryId>,
    cutoff: crate::time::UnixTime,
) -> Result<(Vec<FailedStart>, FollowUps)> {
    let state = tx.state();
    let starting = (record::entries(&state).into_iter())
        .filter(|entry| entry.core.state == EntryState::Starting)
        .map(|entry| {
            let space = entry.space().cloned();
            (
                entry.id().clone(),
                entry.queued.clone(),
                entry.kind(),
                space,
            )
        });
    // A start the daemon makes carries its environment; a waiting wrapper's
    // restore holds its own place.
    let stale = (starting.into_iter())
        .filter(|(_, queued, ..)| queued.env().is_some())
        .filter(|(_, queued, ..)| (queued.entry().seen_at).is_some_and(|seen| seen < cutoff))
        .map(|(id, queued, kind, space)| (id, queued.into_entry().name, kind, space));
    let (mut failures, mut follow_ups) = (Vec::new(), FollowUps::default());
    for (id, name, kind, space) in stale {
        if held.contains(&id) {
            continue;
        }
        let failure = match (kind, space) {
            (QueueKind::Launch, _) => {
                let (failure, ended) = expire_launch(tx, &id)?;
                follow_ups = follow_ups.and(ended);
                failure
            }
            (QueueKind::Restore, Some(space)) => Some(FailedStart::UnstartedRestore(name, space)),
            // Jobs carry no start environment, a restore is always of a
            // space's agent, and the queue keeps no command's entry.
            (
                QueueKind::Job | QueueKind::Restore | QueueKind::Command | QueueKind::SeedBuild,
                _,
            ) => None,
        };
        super::store::remove_entries(tx, std::slice::from_ref(&id))?;
        failures.extend(failure);
    }
    Ok((failures, follow_ups))
}

/// End the expired launch `id`, which its recorded space keeps as failed.
fn expire_launch(tx: &Write<'_>, id: &QueueEntryId) -> Result<(Option<FailedStart>, FollowUps)> {
    let (failed, follow_ups) = super::failures::end_start(tx, id, ENDED)?;
    let failure = failed.map(|failed| match (failed.space, failed.kept) {
        (Some(space), true) => FailedStart::KeptLaunch(space),
        _ => FailedStart::UnopenedLaunch(failed.name),
    });
    Ok((failure, follow_ups))
}

#[cfg(test)]
mod tests;
