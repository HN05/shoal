//! Atomic expiry of starting queue entries and its reportable failures.
use shoal_store::Write;
use std::collections::HashSet;

use anyhow::Result;
use shoal_store::agent_queue::EntryState;

use super::failures::Failed;
use super::store::record;
use crate::alerting::Alerting;
use crate::follow_ups::FollowUps;
use crate::state::QueueKind;
use shoal_ids::queue_entry_ids::QueueEntryId;

/// Why a launch that expired failed.
pub const ENDED: &str = "its launch ended before its agent started";

/// End unheld, daemon-started entries older than `cutoff`: a launch stays
/// on its recorded space as failed, and anything else goes. `alerting`
/// records the failure of each launch and restore.
pub fn expire_starts(
    tx: &Write<'_>,
    alerting: &Alerting,
    held: &HashSet<QueueEntryId>,
    cutoff: crate::time::UnixTime,
) -> Result<FollowUps> {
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
    let (mut failures, mut follow_ups) = (FollowUps::default(), FollowUps::default());
    for (id, name, kind, space) in stale {
        if held.contains(&id) {
            continue;
        }
        let failure = match (kind, space) {
            (QueueKind::Launch, _) => {
                let (failure, ended) = expire_launch(tx, alerting, &id)?;
                follow_ups = follow_ups.and(ended);
                failure
            }
            (QueueKind::Restore, Some(space)) => super::failures::queue_failure(
                tx,
                alerting,
                name,
                Some(space),
                "its restore ended before the agent started",
            )?,
            // Jobs carry no start environment, a restore is always of a
            // space's agent, and the queue keeps no command's entry.
            (
                QueueKind::Job | QueueKind::Restore | QueueKind::Command | QueueKind::SeedBuild,
                _,
            ) => FollowUps::default(),
        };
        super::store::remove_entries(tx, std::slice::from_ref(&id))?;
        failures = failures.and(failure);
    }
    Ok(failures.and(follow_ups))
}

/// End the expired launch `id`, which its recorded space keeps as failed,
/// returning what follows its failure's alert beside what follows its end.
fn expire_launch(
    tx: &Write<'_>,
    alerting: &Alerting,
    id: &QueueEntryId,
) -> Result<(FollowUps, FollowUps)> {
    let (failed, follow_ups) = super::failures::end_start(tx, id, ENDED)?;
    let failure = match failed {
        None => FollowUps::default(),
        Some(Failed {
            space: Some(space),
            kept: true,
            ..
        }) => super::failures::launch_failed(tx, alerting, &space, ENDED)?,
        Some(failed) => super::failures::queue_failure(
            tx,
            alerting,
            failed.name,
            None,
            "its launch ended without opening the workspace",
        )?,
    };
    Ok((failure, follow_ups))
}

#[cfg(test)]
mod tests;
