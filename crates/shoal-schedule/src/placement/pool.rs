//! Which tasks wait unplaced in the hub's pool, and when a machine may claim
//! one; `docs/design/hub.md#the-pool` says why.
use std::time::Duration;

use super::{
    Placement, balanced,
    snapshot::{Lifetime, Machine, Snapshot, Weight},
};
use shoal_ids::member_ids::MemberId;

/// How long a claim waits for each machine ranked ahead of the claimer, so
/// the best-ranked machine with room claims first.
pub const CLAIM_STEP: Duration = Duration::from_secs(15);

/// Whether the task of `snapshot` waits unplaced: it is heavy on every
/// connected machine it fits, which then each weigh it alike, and none of
/// those it may go to starts it now. Lasting work counts only a machine that
/// is not at risk, as placement sends it to no other. A task no machine fits
/// stays with its caller, as placement leaves it.
pub fn waits_unplaced(snapshot: &Snapshot) -> bool {
    let request = &snapshot.request;
    let weights: Vec<(&Machine, Weight)> = (snapshot.machines.iter())
        .filter_map(|machine| Some((machine, request.weight_on(machine).ok()?)))
        .collect();
    let heavy = !weights.is_empty() && weights.iter().all(|(_, weight)| *weight == Weight::Heavy);
    let starts_now = |(machine, weight): &(&Machine, Weight)| {
        balanced::admits_now(*weight, machine)
            && (request.lifetime == Lifetime::Disposable || !balanced::at_risk(machine))
    };
    heavy && !weights.iter().any(starts_now)
}

/// How long `machine` holds back its claim of a task `placement` ranks it
/// for, from when it first could claim the task: a [`CLAIM_STEP`] for each
/// machine ranked ahead of it. None where `placement` does not rank it, so
/// it may not claim the task.
pub fn claim_delay(placement: &Placement, machine: &MemberId) -> Option<Duration> {
    let ahead = (placement.ranked.iter()).position(|placed| &placed.machine == machine)?;
    Some(steps(ahead))
}

/// How long `machine` holds back its claim of a CI job, as [`claim_delay`]
/// says where `placement` ranks it, else until every machine it ranks had
/// its turn. Placement ranks machines by the heavy agents' room, while a
/// job's room is its runner's, which the claimer checks itself.
pub fn job_claim_delay(placement: &Placement, machine: &MemberId) -> Duration {
    claim_delay(placement, machine).unwrap_or_else(|| steps(placement.ranked.len()))
}

/// The wait for `ahead` machines ranked ahead.
fn steps(ahead: usize) -> Duration {
    CLAIM_STEP.saturating_mul(u32::try_from(ahead).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests;
