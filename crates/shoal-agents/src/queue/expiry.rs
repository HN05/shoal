//! Atomic expiry of starting queue entries and its reportable failures.
use shoal_store::Write;
use std::collections::HashSet;

use anyhow::Result;
use shoal_store::agent_queue::EntryState;

use super::store::record;
use crate::follow_ups::FollowUps;
use crate::state::QueueKind;
use shoal_ids::queue_entry_ids::QueueEntryId;

/// Why a launch that expired failed.
pub const ENDED: &str = "its launch ended before its agent started";

/// End unheld, daemon-started entries older than `cutoff`: a launch stays
/// on its recorded space as failed, and anything else goes. Return
/// reportable failures, which the caller reports only once its transaction
/// commits, with the follow-ups of the launches that end.
pub fn expire_starts(
    tx: &Write<'_>,
    held: &HashSet<QueueEntryId>,
    cutoff: crate::time::UnixTime,
) -> Result<(Vec<FollowUps>, FollowUps)> {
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
            (QueueKind::Restore, Some(space)) => Some(super::failures::queue_failure(
                name,
                Some(space),
                "its restore ended before the agent started",
            )),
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
fn expire_launch(tx: &Write<'_>, id: &QueueEntryId) -> Result<(Option<FollowUps>, FollowUps)> {
    let (failed, follow_ups) = super::failures::end_start(tx, id, ENDED)?;
    let failure = failed.map(|failed| match (failed.space, failed.kept) {
        (Some(space), true) => {
            FollowUps::call(crate::follow_ups::Call::LaunchFailed(space, ENDED.into()))
        }
        _ => super::failures::queue_failure(
            failed.name,
            None,
            "its launch ended without opening the workspace",
        ),
    });
    Ok((failure, follow_ups))
}

#[cfg(test)]
mod tests;
