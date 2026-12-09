//! Which tasks wait unplaced in the hub's pool, how scarce the machines
//! that could start one are, which bidding machine the hub grants a start
//! or a CI job, and when a machine may claim a CI job;
//! `docs/design/hub.md#the-pool` says why.
use std::time::Duration;

use shoal_protocol::placement::{
    Placement, Policy,
    snapshot::{Capacity, Machine, Request, Snapshot, Weight},
};

use super::{Balanced, Placer, fitting::Fits};
use shoal_ids::member_ids::MemberId;

/// How long a job's claim waits for each machine ranked ahead of the
/// claimer, so the best-ranked machine with room claims first.
pub const CLAIM_STEP: Duration = Duration::from_secs(15);

/// Whether the task of `snapshot` waits unplaced in the pool: it is heavy
/// on every connected machine it fits, which then each weigh it alike, so
/// the bids of those with room decide where it goes, whatever room they
/// reported. A task no machine fits stays with its caller, as placement
/// leaves it.
pub fn pools(snapshot: &Snapshot) -> bool {
    let request = &snapshot.request;
    let mut weights = (snapshot.machines.iter())
        .filter_map(|machine| request.weight_on(machine).ok())
        .peekable();
    weights.peek().is_some() && weights.all(|weight| weight == Weight::Heavy)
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
    /// Whether `shoal queue start` asks for the task on the machine now,
    /// which the hub grants at once, as it grants a start the command
    /// names.
    pub now: bool,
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

/// Which of `bids`, in the order they came, the hub grants the start of
/// `snapshot`, whose machines are the connected ones as they last
/// reported, where `scarcity` joined machines fit it and the bids' window
/// has `closed` or not. It grants at once a bid `shoal queue start` made,
/// the only machine that fits the start, or the best bid where no ranked
/// machine yet to bid could beat it; once the window closes, the best bid.
pub fn arbitrate(snapshot: &Snapshot, bids: &[Bid], scarcity: u32, closed: bool) -> Arbitration {
    if let Some(bid) = granted_at_once(bids, scarcity) {
        return Arbitration::Grant(bid.machine.clone());
    }
    let placement = Balanced.place(&with_bids(snapshot, bids));
    let Some(best) = best_bid(&placement, bids) else {
        return Arbitration::Wait;
    };
    if !closed && beatable(&placement, bids, best) {
        return Arbitration::Wait;
    }
    Arbitration::Grant(best.machine.clone())
}

/// Which of `bids`, in the order they came, the hub grants the CI job of
/// `snapshot`, as [`arbitrate`] reads its inputs, under the hub's placement
/// `policy`. A job's room is its runner's, which no capacity report
/// carries, so the hub judges no machine that has yet to bid. It grants at
/// once a bid `shoal queue start` made, the only machine that fits the job,
/// or the best bid once every machine that fits it has bid; else the best
/// bid once the window closes. Under `local`, which keeps work where it is
/// found, the first bid wins at once.
pub fn arbitrate_job(
    snapshot: &Snapshot,
    bids: &[Bid],
    (scarcity, closed): (u32, bool),
    policy: Policy,
) -> Arbitration {
    let first = (policy == Policy::Local).then(|| bids.first()).flatten();
    if let Some(bid) = granted_at_once(bids, scarcity).or(first) {
        return Arbitration::Grant(bid.machine.clone());
    }
    let every_one_bid = bids.len() >= usize::try_from(scarcity).unwrap_or(usize::MAX);
    if !closed && !every_one_bid {
        return Arbitration::Wait;
    }
    let placement = Balanced.place(&with_bids(snapshot, bids));
    match best_bid(&placement, bids) {
        Some(best) => Arbitration::Grant(best.machine.clone()),
        None => Arbitration::Wait,
    }
}

/// The bid of `bids` the hub grants at once, whatever the others: one
/// `shoal queue start` made, else the first where at most one joined
/// machine fits the task.
fn granted_at_once(bids: &[Bid], scarcity: u32) -> Option<&Bid> {
    let only = (scarcity <= 1).then(|| bids.first()).flatten();
    bids.iter().find(|bid| bid.now).or(only)
}

/// The best of `bids` as `placement` ranks their machines: a bidder that
/// starts the task in free room goes ahead of one that must displace
/// running work, then the better ranked.
fn best_bid<'a>(placement: &Placement, bids: &'a [Bid]) -> Option<&'a Bid> {
    (bids.iter()).min_by_key(|bid| (bid.displaces, placement.rank_of(&bid.machine)))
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
