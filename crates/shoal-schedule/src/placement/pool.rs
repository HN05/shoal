//! Which tasks wait unplaced in the hub's pool, how scarce the machines
//! that could start one are, and which bidding machine the hub grants a
//! start or a CI job; `docs/design/hub.md#the-pool` says why.
use std::time::Duration;

use shoal_protocol::placement::{
    Placement, Policy,
    snapshot::{Capacity, Machine, Request, SeedDelay, Snapshot, Weight},
};

use super::{
    Balanced, Placer,
    balanced::{has_room, seed_delay_on, seed_key},
    fitting::Fits,
};
use shoal_ids::member_ids::MemberId;

/// How long the hub collects the bids for a task before it grants the
/// best-ranked bidder, unless a warmer seed extends it: long enough for the
/// machines that read the same offer to bid, short beside how long a start
/// or a job takes.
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
    /// Wait for the window to close, `closes` after it opened, since a
    /// machine that has yet to bid may still beat every bidder.
    Wait { closes: Duration },
}

/// Which of `bids`, in the order they came, the hub grants the start of
/// `snapshot`, whose machines are the connected ones as they last
/// reported, where `scarcity` joined machines fit it and its window opened
/// `elapsed` ago. It grants at once the only machine that fits the start,
/// or the best bid where no ranked machine yet to bid could beat it; once
/// the window [closes](closes), the best bid. It judges only [the bids of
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
    let closes = closes(&snapshot, bids);
    let placement = Balanced.place(&snapshot);
    let Some(best) = best_bid(&placement, bids) else {
        return Arbitration::Wait { closes };
    };
    if elapsed < closes && beatable(&placement, bids, best) {
        return Arbitration::Wait { closes };
    }
    Arbitration::Grant(best.machine.clone())
}

/// Which of `bids`, in the order they came, the hub grants the CI job of
/// `snapshot`, whose machines are those that take it, as [`arbitrate`]
/// reads its other inputs, under the hub's placement `policy`. A job's
/// room is its runner's, which no capacity report carries, so the hub
/// judges no machine that has yet to bid. It grants at once the only
/// machine that fits the job, or the best bid once every machine that fits
/// it has bid; else the best bid once the window [closes](closes). Under
/// `local`, which keeps work where it is
/// found, the first bid wins at once.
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
    let closes = closes(&snapshot, bids);
    let every_one_bid = bids.len() >= usize::try_from(scarcity).unwrap_or(usize::MAX);
    if elapsed < closes && !every_one_bid {
        return Arbitration::Wait { closes };
    }
    let placement = Balanced.place(&snapshot);
    match best_bid(&placement, bids) {
        Some(best) => Arbitration::Grant(best.machine.clone()),
        None => Arbitration::Wait { closes },
    }
}

/// How long after it opened the window of `bids` closes, over `snapshot`,
/// which holds the bidders as they bid: after [`WINDOW`], or while a
/// machine yet to bid fits the task and has room for it by its last report,
/// with a shorter seed delay than every bidder's, after the shortest
/// bidder's seed delay. Waiting no longer than going without the warmer
/// seed costs never loses more than that delay again, and needs no guess of
/// when the warmer machine bids. A bidder that cannot tell its delay
/// extends nothing.
fn closes(snapshot: &Snapshot, bids: &[Bid]) -> Duration {
    let request = &snapshot.request;
    let bidding = |machine: &Machine| bids.iter().any(|bid| bid.machine == machine.id);
    let (bidders, others): (Vec<&Machine>, Vec<&Machine>) = snapshot
        .machines
        .iter()
        .partition(|machine| bidding(machine));
    let shortest = (bidders.iter())
        .filter_map(|machine| seed_delay_on(request, machine))
        .min();
    let Some(shortest) = shortest else {
        return WINDOW;
    };
    let warmer = (others.iter())
        .filter(|machine| has_room(request, machine))
        .any(|machine| seed_key(seed_delay_on(request, machine)) < seed_key(Some(shortest)));
    match warmer {
        true => WINDOW.max(shortest.duration()),
        false => WINDOW,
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

/// The `bids` that [take part](takes_part) in arbitrating `snapshot`.
fn bids_in(snapshot: &Snapshot, bids: &[Bid]) -> Vec<Bid> {
    let taking_part = |bid: &&Bid| takes_part(snapshot, bid);
    bids.iter().filter(taking_part).cloned().collect()
}

/// Whether `bid` takes part in arbitrating `snapshot`: its machine is one
/// the snapshot holds. A bid outlives its call while the window stays open,
/// and one whose machine has since disconnected or stopped taking the task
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
