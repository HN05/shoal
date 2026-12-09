//! Which tasks wait unplaced in the hub's pool, how scarce the machines
//! that could start one are, which bidding machine the hub grants a start,
//! and when a machine may claim a CI job; `docs/design/hub.md#the-pool`
//! says why.
use std::time::Duration;

use shoal_protocol::placement::{
    Placement,
    snapshot::{Capacity, Lifetime, Machine, Request, Snapshot, Weight},
};

use super::{Balanced, Placer, balanced, fitting::Fits};
use shoal_ids::member_ids::MemberId;

/// How long a job's claim waits for each machine ranked ahead of the
/// claimer, so the best-ranked machine with room claims first.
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

/// How many of `machines` could start the task of `request` by what each
/// last registered, whether or not it admits new work now, so a machine
/// that is briefly paused, away or dark still counts.
pub fn scarcity(request: &Request, machines: &[Machine]) -> u32 {
    let fitting = (machines.iter()).filter(|machine| request.fits_registered(machine));
    fitting.count().try_into().unwrap_or(u32::MAX)
}

/// A machine's bid for a pooled task, which its admission picked, with the
/// capacity it measured as it bid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bid {
    pub machine: MemberId,
    pub capacity: Capacity,
    /// Whether the machine starts the task only by displacing running
    /// work, rather than in free room.
    pub displaces: bool,
}

/// What the hub does with the bids for a pooled task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arbitration {
    /// Grant the task to this bidder, so every other bid loses.
    Grant(MemberId),
    /// Wait for the window to close, since a machine that has yet to bid
    /// may still beat every bidder.
    Wait,
}

/// Which of `bids`, in the order they came, the hub grants the task of
/// `snapshot`, whose machines are the connected ones as they last
/// reported, where `scarcity` joined machines fit it and the bids' window
/// has `closed` or not. A bidder that starts the task in free room goes
/// ahead of one that must displace running work, then `balanced` ranks
/// them over the bids' capacities. It grants at once the only machine
/// that fits the task, or the best bid where no ranked machine yet to bid
/// could beat it; once the window closes, the best bid.
pub fn arbitrate(snapshot: &Snapshot, bids: &[Bid], scarcity: u32, closed: bool) -> Arbitration {
    let Some(first) = bids.first() else {
        return Arbitration::Wait;
    };
    if scarcity <= 1 {
        return Arbitration::Grant(first.machine.clone());
    }
    let placement = Balanced.place(&with_bids(snapshot, bids));
    let rank = |bid: &Bid| (bid.displaces, placement.rank_of(&bid.machine));
    let best = bids.iter().min_by_key(|bid| rank(bid)).unwrap_or(first);
    if !closed && beatable(&placement, bids, best) {
        return Arbitration::Wait;
    }
    Arbitration::Grant(best.machine.clone())
}

/// Whether a machine `placement` ranks that has yet to bid could beat
/// `best` of `bids`: any could where `best` must displace, since a bid in
/// free room beats it; else one ranked ahead of it.
fn beatable(placement: &Placement, bids: &[Bid], best: &Bid) -> bool {
    let contenders = match best.displaces {
        true => &placement.ranked[..],
        false => &placement.ranked[..placement.rank_of(&best.machine)],
    };
    let bidding = |machine: &MemberId| bids.iter().any(|bid| &bid.machine == machine);
    contenders.iter().any(|placed| !bidding(&placed.machine))
}

/// `snapshot` with each bidder's capacity taken from its bid. A bidder
/// holds a slot for the task, so it starts the task now, and nothing that
/// waits there goes ahead of it.
fn with_bids(snapshot: &Snapshot, bids: &[Bid]) -> Snapshot {
    let mut snapshot = snapshot.clone();
    for machine in &mut snapshot.machines {
        if let Some(bid) = bids.iter().find(|bid| bid.machine == machine.id) {
            let mut capacity = bid.capacity.clone();
            capacity.heavy_free = capacity.heavy_free.max(1);
            capacity.heavy_waiting = 0;
            machine.capacity = Some(capacity);
        }
    }
    snapshot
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
