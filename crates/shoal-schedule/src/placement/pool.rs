//! Which tasks wait unplaced in the hub's pool, how scarce the machines
//! that could start one are, and which bidding machine the hub grants a
//! start or a CI job; `docs/design/hub.md#the-pool` says why.
use shoal_protocol::placement::{
    Placement, Policy,
    snapshot::{Capacity, Machine, Request, SeedDelay, Snapshot, Weight},
};

use super::{Balanced, Placer, fitting::Fits};
use shoal_ids::member_ids::MemberId;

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
    /// How long until the machine's seed of the task's repository holds the
    /// default branch's tip, none where it cannot tell.
    pub seed_delay: Option<SeedDelay>,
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
/// has `closed` or not. It grants at once the only machine that fits the
/// start, or the best bid where no ranked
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
/// once the only machine that fits the job, or the best bid once every machine that fits it has bid; else the best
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

/// The bid of `bids` the hub grants at once, whatever the others: the
/// first where at most one joined machine fits the task.
fn granted_at_once(bids: &[Bid], scarcity: u32) -> Option<&Bid> {
    (scarcity <= 1).then(|| bids.first()).flatten()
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

/// `snapshot` with each bidder's room and seed delay taken from its bid. A
/// bidder holds room for the task, so it starts the task now, and nothing
/// that waits there goes ahead of it. What it registers and whether it is
/// at risk stay as it last reported them, since its queue's room says
/// neither.
fn with_bids(snapshot: &Snapshot, bids: &[Bid]) -> Snapshot {
    let mut snapshot = snapshot.clone();
    let origin = snapshot.request.origin.as_deref();
    for machine in &mut snapshot.machines {
        if let Some(bid) = bids.iter().find(|bid| bid.machine == machine.id) {
            let mut reported = machine.capacity.take().unwrap_or_default();
            let registered = (reported.repositories.iter_mut())
                .find(|registered| Some(registered.origin.as_str()) == origin);
            if let Some(registered) = registered {
                registered.seed_delay = bid.seed_delay;
            }
            machine.capacity = Some(Capacity {
                repositories: reported.repositories,
                launches: reported.launches,
                at_risk: reported.at_risk,
                heavy_free: bid.capacity.heavy_free.max(1),
                heavy_waiting: 0,
                ..bid.capacity.clone()
            });
        }
    }
    snapshot
}

#[cfg(test)]
mod tests;
