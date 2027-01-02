use std::time::Duration;

use shoal_protocol::placement::{
    Placement, Policy,
    snapshot::{Capacity, Machine, Request, SeedDelay, Snapshot, Weight},
};

use super::{Balanced, Placer, fitting::Fits};
use shoal_ids::member_ids::MemberId;

/// How long after a task's first bid the hub grants its best-ranked bidder:
/// long enough for the machines that read the same offer to bid, short
/// beside how long a start or a job takes. Nothing extends it, since every
/// bidder holds room meanwhile.
pub const WINDOW: Duration = Duration::from_secs(2);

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bid {
    pub machine: MemberId,
    pub capacity: Capacity,
    /// How long until the machine's seed of the task's repository holds the
    /// default branch's tip, none where it cannot tell.
    pub seed_delay: Option<SeedDelay>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arbitration {
    Grant(MemberId),
    /// A machine that has yet to bid may still beat every bidder.
    Wait,
    /// The window closed without a bid the hub may grant, so the task stays
    /// in the pool.
    Leave,
}

/// Which of `bids`, in the order they came, the hub grants the start of
/// `snapshot`, whose machines are the connected ones as they last
/// reported, where `scarcity` joined machines fit it and its window opened
/// `elapsed` ago. It grants at once the only machine that fits the start,
/// or the best bid where no ranked machine yet to bid could beat it; once
/// [`WINDOW`] passed, the best bid. It judges only [the bids of
/// machines the snapshot holds](bids_in).
pub fn arbitrate(
    snapshot: &Snapshot,
    bids: &[Bid],
    scarcity: u32,
    elapsed: Duration,
) -> Arbitration {
    let bids = &bids_in(snapshot, bids);
    if let Some(bid) = granted_at_once(bids, scarcity) {
        return Arbitration::Grant(bid.machine.clone());
    }
    let snapshot = with_bids(snapshot, bids);
    let placement = Balanced.place(&snapshot);
    match best_bid(&placement, bids) {
        Some(best) if elapsed >= WINDOW || !beatable(&placement, bids, best) => {
            Arbitration::Grant(best.machine.clone())
        }
        _ => ungranted(elapsed),
    }
}

/// Which of `bids`, in the order they came, the hub grants the CI job of
/// `snapshot`, whose machines are those that take it, as [`arbitrate`]
/// reads its other inputs, under the hub's placement `policy`. A job's
/// room is its runner's, which no capacity report carries, so the hub
/// judges no machine that has yet to bid. It grants at once the only
/// machine that fits the job, or the best bid once every machine that fits
/// it has bid; else the best bid once [`WINDOW`] passed. Under `local`, which
/// keeps work where it is found, the first bid wins at once.
pub fn arbitrate_job(
    snapshot: &Snapshot,
    bids: &[Bid],
    (scarcity, elapsed): (u32, Duration),
    policy: Policy,
) -> Arbitration {
    let bids = &bids_in(snapshot, bids);
    let first = (policy == Policy::Local).then(|| bids.first()).flatten();
    if let Some(bid) = granted_at_once(bids, scarcity).or(first) {
        return Arbitration::Grant(bid.machine.clone());
    }
    let snapshot = with_bids(snapshot, bids);
    let every_one_bid = bids.len() >= usize::try_from(scarcity).unwrap_or(usize::MAX);
    let placement = Balanced.place(&snapshot);
    match best_bid(&placement, bids) {
        Some(best) if elapsed >= WINDOW || every_one_bid => {
            Arbitration::Grant(best.machine.clone())
        }
        _ => ungranted(elapsed),
    }
}

fn ungranted(elapsed: Duration) -> Arbitration {
    match elapsed < WINDOW {
        true => Arbitration::Wait,
        false => Arbitration::Leave,
    }
}

fn granted_at_once(bids: &[Bid], scarcity: u32) -> Option<&Bid> {
    (scarcity <= 1).then(|| bids.first()).flatten()
}

fn best_bid<'a>(placement: &Placement, bids: &'a [Bid]) -> Option<&'a Bid> {
    (bids.iter()).min_by_key(|bid| placement.rank_of(&bid.machine))
}

fn beatable(placement: &Placement, bids: &[Bid], best: &Bid) -> bool {
    let bidding = |machine: &MemberId| bids.iter().any(|bid| &bid.machine == machine);
    (placement.ranked[..placement.rank_of(&best.machine)].iter())
        .any(|placed| !bidding(&placed.machine))
}

fn bids_in(snapshot: &Snapshot, bids: &[Bid]) -> Vec<Bid> {
    let taking_part = |bid: &&Bid| takes_part(snapshot, bid);
    bids.iter().filter(taking_part).cloned().collect()
}

/// A bid whose machine has since disconnected or stopped taking the task
/// counts for nothing.
pub fn takes_part(snapshot: &Snapshot, bid: &Bid) -> bool {
    (snapshot.machines.iter()).any(|machine| machine.id == bid.machine)
}

/// `snapshot` with each bidder's room and seed delay taken from its bid. A
/// bidder holds room for the task, so it starts the task now, and nothing
/// that waits there goes ahead of it. What it registers and whether it is
/// at risk stay as it last reported them, since its queue's room says
/// neither.
fn with_bids(snapshot: &Snapshot, bids: &[Bid]) -> Snapshot {
    let mut snapshot = snapshot.clone();
    let origin = snapshot.request.origin.as_ref();
    for machine in &mut snapshot.machines {
        if let Some(bid) = bids.iter().find(|bid| bid.machine == machine.id) {
            let mut reported = machine.capacity.take().unwrap_or_default();
            let registered = (reported.repositories.iter_mut())
                .find(|registered| Some(&registered.origin) == origin);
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
