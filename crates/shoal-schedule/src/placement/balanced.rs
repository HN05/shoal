//! The `balanced` placement policy. It ranks machines by stages, each a
//! function that yields a key and, where it prefers the machine, a reason;
//! `docs/design/hub.md#policies` says why they come in this order.
use std::cmp::Reverse;

use shoal_protocol::placement::{
    Placed, Placement, Reason, Skipped,
    snapshot::{Capacity, DEMAND_WINDOW, Lifetime, Machine, Request, SeedDelay, Snapshot, Weight},
};

use super::{
    Placer,
    fitting::{Fits, Fitting},
};

/// The share of the [`DEMAND_WINDOW`], in percent, of each step by which a
/// machine's exclusive demand ranks it later for work of other
/// repositories, so a demand below one step costs nothing.
const DEMAND_STEP_PERCENT: u64 = 10;

/// The factor of the steps by which the speed stage ranks machines, counted
/// from an average one toward zero, so a machine less than a step faster
/// or slower ranks as average and the noise of medians leaves the choice to
/// room.
const SPEED_STEP: f64 = 1.25;

/// The `balanced` policy. It ranks only the machines with room the start's
/// lifetime may go to and the caller's machine, so a start no such machine
/// has room for stays on the caller's.
#[derive(Debug, Clone, Copy, Default)]
pub struct Balanced;

impl Placer for Balanced {
    fn place(&self, snapshot: &Snapshot) -> Placement {
        let request = &snapshot.request;
        let mut placement = Placement::default();
        let overflow = overflows(request, &snapshot.machines);
        let mut ranked = Vec::new();
        for machine in &snapshot.machines {
            match request.fitting_on(machine) {
                Err(why) => placement.skipped.push(Skipped {
                    machine: machine.id.clone(),
                    why,
                }),
                Ok(fitting) => ranked.extend(rank(request, (machine, fitting), overflow)),
            }
        }
        ranked.sort_by(|(first, _), (second, _)| first.cmp(second));
        placement.ranked = ranked.into_iter().map(|(_, placed)| placed).collect();
        placement
    }
}

/// Where a machine ranks, lowest first: each stage's key in the order the
/// stages apply, then its name. A `bool` key is false where its stage
/// prefers the machine.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Rank<'a> {
    fit: Fit,
    exclusive_waiting: bool,
    lifetime: bool,
    caller: bool,
    light_room: RoomKey,
    exclusive_demand: u64,
    waits: bool,
    seed: SeedKey,
    speed: i32,
    heavy_room: RoomKey,
    name: &'a str,
}

/// What a stage makes of a machine: its key, and the reason when it
/// prefers the machine.
type Stage<K> = (K, Option<Reason>);

/// Where `machine`, where the start runs as `fitting` says, ranks, with the
/// reason of the first stage that prefers it. None for a machine the hard
/// rules keep the start from.
fn rank<'a>(
    request: &Request,
    (machine, fitting): (&'a Machine, Fitting<'_>),
    overflow: bool,
) -> Option<(Rank<'a>, Placed)> {
    let weight = fitting.weight;
    let room = room(weight, machine);
    let fit = fit(request, (machine, weight), room.is_some(), overflow)?;
    let exclusive_waiting = exclusive_waiting(fitting.origin, machine);
    let lifetime = lifetime(request, machine);
    let caller = caller(request, machine);
    let exclusive_demand = exclusive_demand(fitting.origin, machine);
    let waits = waits(weight, machine);
    let seed = seed(fitting, machine);
    let speed = speed(fitting, machine);
    let (light_room, heavy_room) = room_by_weight(weight, room);
    let rank = Rank {
        fit: fit.0,
        exclusive_waiting: exclusive_waiting.0,
        lifetime: lifetime.0,
        caller: caller.0,
        light_room: light_room.0,
        exclusive_demand: exclusive_demand.0,
        waits: waits.0,
        seed: seed.0,
        speed: speed.0,
        heavy_room: heavy_room.0,
        name: &machine.name,
    };
    let reason = [
        fit.1,
        exclusive_waiting.1,
        lifetime.1,
        caller.1,
        light_room.1,
        exclusive_demand.1,
        waits.1,
        seed.1,
        speed.1,
        heavy_room.1,
    ];
    let placed = Placed {
        machine: machine.id.clone(),
        reason: reason.into_iter().flatten().next()?,
    };
    Some((rank, placed))
}

/// Whether a start may go to a machine by the hard rules: one with room it
/// may go to, then one where it would wait while it overflows, before the
/// caller's without room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    Room,
    Waits,
    Caller,
}

/// Whether lasting work overflows to the `intermittent` machines: no
/// `always_on` machine among `machines` that fits it admits it now.
fn overflows(request: &Request, machines: &[Machine]) -> bool {
    let admits = |machine: &Machine| {
        lasts(machine)
            && (request.weight_on(machine)).is_ok_and(|weight| admits_now(weight, machine))
    };
    request.lifetime == Lifetime::Lasting && !machines.iter().any(admits)
}

/// The hard rules, past `Request::unfit`: lasting work goes only to an
/// `always_on` machine with room that is not at risk, or while it
/// `overflow`s to an `intermittent` one not at risk that admits it now, at
/// the start's `weight` there, ahead of those where it would wait.
/// Disposable work goes to any with room. Otherwise the start stays on the
/// caller's machine. None for any other machine.
fn fit(
    request: &Request,
    (machine, weight): (&Machine, Weight),
    room: bool,
    overflow: bool,
) -> Option<Stage<Fit>> {
    let lifetime = request.lifetime;
    if overflow && !machine.always_on && !at_risk(machine) && admits_now(weight, machine) {
        return Some((Fit::Room, Some(Reason::Overflow)));
    }
    let may_go = room && (lasts(machine) || lifetime == Lifetime::Disposable);
    match (may_go, machine.id == request.caller) {
        (true, _) if overflow => Some((Fit::Waits, None)),
        (true, _) => Some((Fit::Room, None)),
        (false, true) => Some((Fit::Caller, Some(Reason::Caller { lifetime }))),
        (false, false) => None,
    }
}

/// Work of another repository than that of `origin`, which it starts in
/// there, avoids a machine where heavy work of a repository it alone serves
/// waits now, since no other machine can take that work.
fn exclusive_waiting(origin: Option<&str>, machine: &Machine) -> Stage<bool> {
    let exclusive = &machine.exclusive;
    let avoided = exclusive.demand.heavy_waiting > 0 && exclusive.leaves_out(origin);
    (avoided, None)
}

/// Disposable work prefers an `intermittent` machine, so the `always_on`
/// machines keep their room for lasting work, which goes to them first.
fn lifetime(request: &Request, machine: &Machine) -> Stage<bool> {
    let preferred = request.lifetime == Lifetime::Disposable && !machine.always_on;
    (!preferred, preferred.then_some(Reason::Intermittent))
}

/// The caller's machine comes first for a start that uses something only
/// that machine has, such as a forked session.
fn caller(request: &Request, machine: &Machine) -> Stage<bool> {
    let caller = machine.id == request.caller && !request.caller_only.is_empty();
    (!caller, caller.then_some(Reason::CallerHasRoom))
}

/// Work of another repository than that of `origin`, which it starts in
/// there, ranks a machine later the more the repositories it alone serves
/// kept it busy over the [`DEMAND_WINDOW`], by steps of
/// [`DEMAND_STEP_PERCENT`], so it keeps room for them.
fn exclusive_demand(origin: Option<&str>, machine: &Machine) -> Stage<u64> {
    let exclusive = &machine.exclusive;
    if !exclusive.leaves_out(origin) {
        return (0, None);
    }
    let percent = exclusive.demand.busy_seconds.saturating_mul(100) / DEMAND_WINDOW.as_secs();
    (percent / DEMAND_STEP_PERCENT, None)
}

/// A heavy start avoids a machine where it would wait, since the heavy work
/// waiting there takes the slots free ahead of it, so it starts now on a
/// slower machine over waiting on a faster one.
fn waits(weight: Weight, machine: &Machine) -> Stage<bool> {
    (
        weight == Weight::Heavy && !admits_now(weight, machine),
        None,
    )
}

/// How a machine ranks by its seed: an unknown delay last, then by whole
/// [`SEED_DELAY_STEP`](shoal_protocol::placement::snapshot::SEED_DELAY_STEP)s.
pub(super) type SeedKey = (bool, u64);

/// Work that starts from its repository's seed goes first where that seed
/// holds the default branch's tip soonest, since elsewhere it waits for a
/// seed build or builds without one.
fn seed(fitting: Fitting<'_>, machine: &Machine) -> Stage<SeedKey> {
    (seed_key(seed_delay(fitting, machine)), None)
}

/// How long `machine` keeps the work of `request` waiting for its seed by
/// what it last reported: none where it cannot tell or the work does not
/// fit it.
pub(super) fn seed_delay_on(request: &Request, machine: &Machine) -> Option<SeedDelay> {
    let fitting = request.fitting_on(machine).ok()?;
    seed_delay(fitting, machine)
}

/// Whether `machine` fits the work of `request` and has room for it, by
/// what it last reported.
pub(super) fn has_room(request: &Request, machine: &Machine) -> bool {
    (request.weight_on(machine)).is_ok_and(|weight| room(weight, machine).is_some())
}

/// The rank of a seed `delay`, none where it is unknown.
pub(super) fn seed_key(delay: Option<SeedDelay>) -> SeedKey {
    (delay.is_none(), delay.map_or(0, SeedDelay::steps))
}

/// How long the work of `fitting` waits on `machine` for its seed: none
/// where the machine cannot tell, and nothing where the work starts from
/// no seed.
pub(super) fn seed_delay(fitting: Fitting<'_>, machine: &Machine) -> Option<SeedDelay> {
    if !fitting.seeded {
        return Some(SeedDelay::CURRENT);
    }
    let capacity = machine.capacity.as_ref()?;
    let registered = capacity.registered(fitting.origin?)?;
    registered.seed_delay
}

/// Whether `machine` may go dark soon, so it takes no lasting work.
pub(super) fn at_risk(machine: &Machine) -> bool {
    (machine.capacity.as_ref()).is_some_and(|capacity| capacity.at_risk)
}

/// Whether lasting work may count on `machine`: an `always_on` one that is
/// not at risk.
fn lasts(machine: &Machine) -> bool {
    machine.always_on && !at_risk(machine)
}

/// Whether `machine` starts a start of `weight` now: a heavy start where it
/// admits a heavy agent now, a light one where it admits a light agent.
pub(super) fn admits_now(weight: Weight, machine: &Machine) -> bool {
    let capacity = machine.capacity.as_ref();
    match weight {
        Weight::Heavy => capacity.is_some_and(admits_heavy_now),
        Weight::Light => capacity.is_some_and(|capacity| capacity.light_free),
    }
}

/// Whether a machine of `capacity` starts a heavy agent placed there now:
/// more heavy slots are free than heavy agents wait there.
fn admits_heavy_now(capacity: &Capacity) -> bool {
    capacity.heavy_free > capacity.heavy_waiting
}

/// Heavy work prefers the machines fastest at its repository, and light
/// work the slowest, which keeps the fast ones free. A machine without a
/// speed there, or where the start runs outside the repository, ranks as
/// one of average speed.
fn speed(fitting: Fitting<'_>, machine: &Machine) -> Stage<i32> {
    let Some(speed) = machine.speed.filter(|_| fitting.origin.is_some()) else {
        return (0, None);
    };
    let steps = (f64::from(speed) / 100.0).log(SPEED_STEP).trunc() as i32;
    match fitting.weight {
        Weight::Heavy => (-steps, (steps > 0).then_some(Reason::Faster { speed })),
        Weight::Light => (steps, (steps < 0).then_some(Reason::Slower { speed })),
    }
}

/// The room stage, as the light start's and as the heavy start's, which
/// ranks every machine alike for a start of the other weight. A light start
/// ranks by room right after the caller's machine, since what it takes from
/// heavy work matters more than the speed it barely uses.
fn room_by_weight(
    weight: Weight,
    room: Option<(RoomKey, Reason)>,
) -> (Stage<RoomKey>, Stage<RoomKey>) {
    let (key, reason) = room.unzip();
    let stage = (key.unwrap_or_default(), reason);
    match weight {
        Weight::Light => (stage, (RoomKey::default(), None)),
        Weight::Heavy => ((RoomKey::default(), None), stage),
    }
}

/// How a machine with room for a start of `weight` ranks among the others
/// by its room, lowest first, with why; none for a machine without room.
fn room(weight: Weight, machine: &Machine) -> Option<(RoomKey, Reason)> {
    let capacity = machine.capacity.as_ref()?;
    match weight {
        Weight::Heavy => heavy_room(capacity),
        Weight::Light => light_room(capacity),
    }
}

/// The rank of a machine among those with room: its tier, then most
/// spare memory, then least heavy work waiting.
type RoomKey = (u8, Reverse<Option<u64>>, u32);

/// How a heavy start ranks on a machine of `capacity`, none without a
/// heavy slot free.
fn heavy_room(capacity: &Capacity) -> Option<(RoomKey, Reason)> {
    let memory_free = capacity.memory_free;
    let waiting = capacity.heavy_waiting;
    let reason = match admits_heavy_now(capacity) {
        true => Reason::HeavySlot { memory_free },
        false => Reason::HeavyWaiting { waiting },
    };
    (capacity.heavy_free > 0).then_some(((0, Reverse(memory_free), waiting), reason))
}

/// How a light start ranks on a machine of `capacity`, by how little heavy
/// capacity it costs there, since memory admission gives heavy agents the
/// same memory. None where admission holds light agents back.
fn light_room(capacity: &Capacity) -> Option<(RoomKey, Reason)> {
    if !capacity.light_free {
        return None;
    }
    let memory_free = capacity.memory_free;
    Some(match (capacity.max_heavy_agents, capacity.heavy_waiting) {
        (Some(0), _) => ((0, Reverse(None), 0), Reason::NoHeavyAgents),
        (_, 0) => (
            (1, Reverse(memory_free), 0),
            Reason::NoHeavyWaiting { memory_free },
        ),
        (_, waiting) => (
            (2, Reverse(None), waiting),
            Reason::HeavyWaiting { waiting },
        ),
    })
}

#[cfg(test)]
mod tests;
