//! When each waiting command, CI job and seed build starts, from what it and
//! the work before it are forecast to hold and use over time. The caller
//! gives the order. A piece of work takes the earliest start that leaves
//! every start before it in that order where it is.
use std::{cmp::Reverse, time::Duration};

use shoal_curves::{Demand, PROFILE_STEP};
use shoal_protocol::time::UnixTime;

mod claim;
mod held_up;
mod ledger;
mod renewed;

pub use held_up::{HeldUp, TimeHeldUp};
pub use renewed::times_differ;

use claim::Claim;
use ledger::{Earliest, Kept, Ledger};

const MOST: Most = Most {
    booked: 50,
    overdue: 200,
};

/// How many waiting entries a pass keeps room for, so that it stays quick in a
/// long queue.
#[derive(Debug, Clone, Copy)]
struct Most {
    /// Behind this many, only overdue ones are booked. The others start where
    /// they fit now.
    booked: usize,
    /// Behind this many overdue ones, all others wait.
    overdue: usize,
}

/// What agents and other programs hold and use. They stay for as long as they
/// like, so no entry waits for them to give it back.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Agents {
    pub memory: u64,
    pub millicores: u64,
}

/// What the machine has for the work, whatever runs now.
#[derive(Debug, Clone, Copy)]
pub struct Room {
    /// The bytes of RAM that the likely demand of everything may fill.
    pub memory: u64,
    /// The bytes of swap that may hold what work needs above its likely
    /// demand.
    pub swap: u64,
    /// The thousandths of a core that work may be likely to use at once,
    /// none where CPU holds nothing back.
    pub millicores: Option<u64>,
    /// The bytes measured free now, less what earlier starts have yet to
    /// take. A forecast gives no start more.
    pub free: u64,
    /// What of all that the builds do not get.
    pub agents: Agents,
    pub shared: Shared,
}

impl Room {
    /// What the agents leave.
    fn beside_agents(self) -> Self {
        let leave = |most: u64, taken: u64| most.saturating_sub(taken);
        Self {
            memory: leave(self.memory, self.agents.memory),
            millicores: (self.millicores).map(|most| leave(most, self.agents.millicores)),
            agents: Agents::default(),
            ..self
        }
    }
}

/// The share of their misses that runs make together, in thousandths. Of the
/// room above likely demand, that share adds up in full and the rest by its
/// squares, as independent misses do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Shared(u16);

impl Shared {
    const WHOLE: u16 = 1000;

    /// What running builds show of it: the bytes they hold `over` their likely
    /// demand as their starts forecast it, less those they hold under it,
    /// against the `room` those forecasts gave them.
    pub fn shown_by(over: i128, room: u128) -> Self {
        let over = u128::try_from(over).unwrap_or(0).min(room);
        match room {
            0 => Self::default(),
            room => Self((over * u128::from(Self::WHOLE) / room) as u16),
        }
    }

    /// Whether rooms that add up to `sum`, and their squares to `squares`,
    /// need more than `left`.
    fn exceed(self, squares: u128, sum: u64, left: u64) -> bool {
        let square = |room: u64| u128::from(room) * u128::from(room);
        if self.0 == 0 {
            return squares > square(left);
        }
        let of_whole = |square: u128, share: u16| square.saturating_mul(u128::from(share));
        let needed =
            of_whole(squares, Self::WHOLE - self.0).saturating_add(of_whole(square(sum), self.0));
        needed > of_whole(square(left), Self::WHOLE)
    }
}

/// Runs of one change, which may all need more than forecast together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Change(pub u32);

/// What a run holds and uses from its start, or from now once it runs.
#[derive(Debug, Clone)]
pub struct Need {
    pub demand: Demand,
    /// When it has ended, none where nothing says.
    pub lasts: Option<Duration>,
    pub change: Option<Change>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Build,
    /// A build without a forecast.
    Unfamiliar,
}

/// A build that runs, or whose start is under way.
#[derive(Debug, Clone)]
pub struct Running {
    pub need: Need,
    pub kind: Kind,
    pub started: UnixTime,
}

#[derive(Debug, Clone)]
pub struct Waiting {
    /// Without a forecast, what to assume of it until its readings give one.
    pub need: Need,
    pub unfamiliar: bool,
    /// Since when it is overdue, as [`HeldUp`] says. From then on, work passes
    /// it only where it could stay for good without delaying it, so none
    /// passes work that needs the whole machine. Work whose likely demand
    /// agents leave no room for gets no such room.
    pub overdue_since: Option<UnixTime>,
    /// Whether it still waits though it was due to start, as [`HeldUp`] says.
    /// Until then, work may also pass it that ends before its booked start.
    pub late: bool,
    /// Whether its forecast rose since it was overdue, as [`HeldUp`] says.
    /// What passed it may then hold it up, so nothing more passes it while it
    /// has no due time to come.
    pub grown: bool,
    /// Whether the machine was cleared for it before. That happens once for
    /// work that may need all that agents leave, or more.
    pub cleared: bool,
}

/// Work by its place in the slices given to [`plan`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    Running(usize),
    Waiting(usize),
}

/// What work ran out of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    /// RAM for its likely demand.
    Memory,
    /// RAM and swap for what may be needed above that.
    Margin,
    Cpu,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Start,
    /// The forecasts leave room now but the measured memory does not, by
    /// `short` bytes.
    Unmeasured {
        short: u64,
    },
    Booked {
        after: Duration,
        /// The work whose end the start waits for, none where it waits for
        /// running work to need less.
        waits_for: Vec<Work>,
        limit: Limit,
    },
    Unbooked(Unbooked),
}

/// Why nothing says when work can start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unbooked {
    /// It fits once this work ends, which nobody can foretell.
    NoKnownEnd(Vec<Work>),
    /// Another build without a forecast runs or starts now, whose readings
    /// come before the next one starts.
    Unfamiliar(Work),
    /// It would take room kept for overdue work, or keep the machine from
    /// clearing for it.
    KeptFor(Work),
    /// Agents and other programs leave `short` bytes too little for its likely
    /// demand. Other work runs around it.
    NoRoom { short: u64 },
    /// It may need all that agents leave, or more, and the machine was cleared
    /// for it once. It holds nothing back until it fits.
    ClearedBefore,
    /// It is behind this work in a queue too long to plan whole, and does not
    /// fit now or could pass overdue work.
    Behind(Work),
}

/// The place of each of `waiting`, in their order.
pub fn plan(room: Room, running: &[Running], waiting: &[Waiting]) -> Vec<Place> {
    plan_most(MOST, room, running, waiting)
}

fn plan_most(most: Most, room: Room, running: &[Running], waiting: &[Waiting]) -> Vec<Place> {
    let claims = claim::claims(room, waiting);
    let mut planner = Planner::new(room.beside_agents(), running);
    let (mut booked, mut overdue) = (0, 0);
    let mut last: Option<Work> = None;
    (waiting.iter().zip(&claims).enumerate())
        .map(|(index, (entry, claim))| {
            let work = Work::Waiting(index);
            let entry = Entry { work, entry, claim };
            if let Some(last) = last {
                let behind = Place::Unbooked(Unbooked::Behind(last));
                if overdue >= most.overdue {
                    return behind;
                }
                if booked >= most.booked && !entry.protected() {
                    return planner.place_now(entry).unwrap_or(behind);
                }
            }
            let place = planner.place(entry);
            if entry.holds_back(&place) {
                booked += 1;
                overdue += usize::from(entry.protected());
                last = Some(work);
            }
            place
        })
        .collect()
}

/// A waiting entry and what it may claim.
#[derive(Debug, Clone, Copy)]
struct Entry<'a> {
    work: Work,
    entry: &'a Waiting,
    claim: &'a Claim,
}

impl Entry<'_> {
    /// Whether the machine was already cleared once for a claim that takes all
    /// agents leave, or more.
    fn cleared(&self) -> bool {
        self.entry.cleared && matches!(self.claim, Claim::Capped(_) | Claim::TooLarge)
    }

    /// Whether work may pass it only beside it, or not at all where it needs
    /// more than the machine has.
    fn protected(&self) -> bool {
        let no_room = matches!(self.claim, Claim::NoRoom { .. });
        self.entry.overdue_since.is_some() && !no_room && !self.cleared()
    }

    /// Whether `place` keeps room for it at a later time.
    fn holds_back(&self, place: &Place) -> bool {
        match place {
            Place::Start | Place::Unmeasured { .. } => false,
            Place::Booked { .. } => true,
            Place::Unbooked(Unbooked::NoRoom { .. }) => false,
            Place::Unbooked(_) => self.protected(),
        }
    }
}

/// Work on the ledger, between two steps from now.
#[derive(Debug, Clone, Copy)]
struct Placed<'a> {
    work: Work,
    need: &'a Need,
    kind: Kind,
    /// None for work that has yet to start.
    started: Option<UnixTime>,
    from: usize,
    until: Option<usize>,
}

impl Placed<'_> {
    /// Whether it started ahead of `entry` once that was overdue.
    fn passed(&self, entry: &Waiting) -> bool {
        let started = self.started.zip(entry.overdue_since);
        started.is_some_and(|(started, since)| started >= since)
    }
}

struct Planner<'a> {
    room: Room,
    placed: Vec<Placed<'a>>,
    ledger: Ledger,
    promises: Vec<Promise>,
    /// The overdue work that nothing may pass.
    clearing_for: Option<Work>,
}

/// Room kept for overdue work: where it goes once the work it waits for has
/// ended, whatever passes it before then.
struct Promise {
    to: Work,
    kept: Kept,
}

/// The work held for good that has to end before some work fits, and the rest.
struct Exits<'a> {
    waits_for: Vec<Work>,
    left: Vec<Placed<'a>>,
}

impl<'a> Planner<'a> {
    fn new(room: Room, running: &'a [Running]) -> Self {
        let mut planner = Self {
            room,
            placed: Vec::new(),
            ledger: Ledger::new(room),
            promises: Vec::new(),
            clearing_for: None,
        };
        for (index, run) in running.iter().enumerate() {
            planner.add(Placed {
                work: Work::Running(index),
                need: &run.need,
                kind: run.kind,
                started: Some(run.started),
                from: 0,
                until: ledger::steps(run.need.lasts),
            });
        }
        planner
    }

    fn add(&mut self, placed: Placed<'a>) {
        self.ledger.add(placed.need, placed.from, placed.until);
        self.placed.push(placed);
    }

    fn place(&mut self, entry: Entry<'a>) -> Place {
        let need = match entry.claim {
            Claim::Whole(need) | Claim::Capped(need) => need,
            Claim::NoRoom { short } => return Place::Unbooked(Unbooked::NoRoom { short: *short }),
            Claim::TooLarge => return self.place_alone(entry),
        };
        if entry.entry.unfamiliar
            && let Some(other) = self.observed_first()
        {
            self.protect(entry, need, None);
            return Place::Unbooked(Unbooked::Unfamiliar(other));
        }
        let promises = self.promises.iter().map(|promise| &promise.kept);
        let (from, place) = match self.ledger.earliest(need, promises) {
            Earliest::From(0, _) => match self.clearing_for {
                Some(alone) => (None, Place::Unbooked(Unbooked::KeptFor(alone))),
                None => return self.start(entry, need),
            },
            _ if entry.cleared() => return Place::Unbooked(Unbooked::ClearedBefore),
            Earliest::From(from, limit) => (
                Some(from),
                self.booked(from, limit.unwrap_or(Limit::Memory)),
            ),
            Earliest::Never {
                promise: Some(promise),
            } => {
                let to = self.promises[promise].to;
                (None, Place::Unbooked(Unbooked::KeptFor(to)))
            }
            Earliest::Never { promise: None } => {
                let exits = self.exits_for(entry.entry, need);
                let waits_for = Unbooked::NoKnownEnd(exits.waits_for);
                (None, Place::Unbooked(waits_for))
            }
        };
        self.protect(entry, need, from);
        if let Some(from) = from {
            self.take(entry, need, from);
        }
        place
    }

    /// Keep overdue work, `booked` from that step, from being held up further.
    fn protect(&mut self, entry: Entry<'a>, need: &Need, booked: Option<usize>) {
        if !entry.protected() {
            return;
        }
        self.promise(entry, need, booked);
        if entry.entry.grown {
            self.clear_for(entry, booked);
        }
    }

    /// Let nothing more start ahead of `entry`, `booked` from that step. Until
    /// it is late, its booking keeps out what ends after that.
    fn clear_for(&mut self, entry: Entry<'a>, booked: Option<usize>) {
        if booked.is_none() || entry.entry.late {
            self.clearing_for.get_or_insert(entry.work);
        }
    }

    /// The start of an entry that gets no booking, none where it has to wait.
    fn place_now(&mut self, entry: Entry<'a>) -> Option<Place> {
        let need = match entry.claim {
            Claim::Whole(need) | Claim::Capped(need) => need,
            Claim::NoRoom { short } => {
                return Some(Place::Unbooked(Unbooked::NoRoom { short: *short }));
            }
            Claim::TooLarge => return None,
        };
        let promises = self.promises.iter().map(|promise| &promise.kept);
        let observing = entry.entry.unfamiliar && self.observed_first().is_some();
        let waits = observing || self.clearing_for.is_some();
        let starts = !waits && self.ledger.fits_now(need, promises);
        starts.then(|| self.start(entry, need))
    }

    /// Work that needs more than the machine has starts once no other build
    /// runs, whatever the agents hold.
    fn place_alone(&mut self, entry: Entry<'a>) -> Place {
        if entry.cleared() && !self.placed.is_empty() {
            return Place::Unbooked(Unbooked::ClearedBefore);
        }
        let endless: Vec<Work> = (self.placed.iter().filter(|other| other.until.is_none()))
            .map(|other| other.work)
            .collect();
        let kept_for = self.promises.first().map(|promise| promise.to);
        let (from, place) = match kept_for.or(self.clearing_for) {
            Some(other) => (None, Place::Unbooked(Unbooked::KeptFor(other))),
            None if !endless.is_empty() => (None, Place::Unbooked(Unbooked::NoKnownEnd(endless))),
            None => match self.placed.iter().filter_map(|other| other.until).max() {
                None => (Some(0), Place::Start),
                Some(from) => (Some(from), self.booked(from, Limit::Memory)),
            },
        };
        if entry.protected() && place != Place::Start {
            self.clear_for(entry, from);
        }
        if let Some(from) = from {
            self.take(entry, &entry.entry.need, from);
        }
        place
    }

    /// Start `entry` where the measured memory has room too. Later work leaves
    /// its room alone while it does not, as running builds may give it back.
    /// Beside agents alone nothing will, so its likely demand decides.
    fn start(&mut self, entry: Entry<'a>, need: &'a Need) -> Place {
        let memory = &need.demand.memory;
        let first = memory.high.at(0);
        let mut short = first.saturating_sub(self.room.free);
        if short > 0 && !self.placed.iter().any(|other| other.from == 0) {
            short = memory.likely.highest().saturating_sub(self.room.free);
            if short > 0 {
                return Place::Unbooked(Unbooked::NoRoom { short });
            }
        }
        self.room.free = self.room.free.saturating_sub(first);
        self.take(entry, need, 0);
        match short {
            0 => Place::Start,
            short => Place::Unmeasured { short },
        }
    }

    fn booked(&self, from: usize, limit: Limit) -> Place {
        let ending = self.placed.iter().filter(|other| other.until == Some(from));
        Place::Booked {
            after: PROFILE_STEP * u32::try_from(from).unwrap_or(u32::MAX),
            waits_for: ending.map(|other| other.work).collect(),
            limit,
        }
    }

    fn take(&mut self, entry: Entry<'a>, need: &'a Need, from: usize) {
        // A later start is planned again before it happens.
        if from == 0 {
            for promise in &mut self.promises {
                promise.kept.ledger.add(need, from, None);
            }
        }
        self.add(Placed {
            work: entry.work,
            need,
            kind: match entry.entry.unfamiliar {
                true => Kind::Unfamiliar,
                false => Kind::Build,
            },
            started: None,
            from,
            until: ledger::steps(need.lasts).map(|steps| from + steps),
        });
    }

    /// The build without a forecast whose readings come first. One booked for
    /// later is planned again before it starts, so it holds up no other.
    fn observed_first(&self) -> Option<Work> {
        let mut placed = self.placed.iter();
        placed
            .find(|other| other.kind == Kind::Unfamiliar && other.from == 0)
            .map(|other| other.work)
    }

    /// Keep room for `entry`, which is `booked` from that step. The room is
    /// kept for good: work that needs it once the entry should have ended could
    /// still hold up an entry that starts later than booked.
    fn promise(&mut self, entry: Entry<'a>, need: &Need, booked: Option<usize>) {
        // Its booking alone keeps work that ends too late from passing.
        if booked.is_some() && !entry.entry.late {
            return;
        }
        let passed = (self.placed.iter()).any(|other| other.passed(entry.entry));
        let (mut ledger, from) = match booked {
            Some(from) if !passed => (self.ledger.clone(), from),
            _ => {
                let mut ledger = Ledger::new(self.room);
                for other in self.exits_for(entry.entry, need).left {
                    ledger.add(other.need, other.from, other.until);
                }
                match ledger.earliest(need, [].iter()) {
                    Earliest::From(from, _) => (ledger, from),
                    Earliest::Never { .. } => return,
                }
            }
        };
        ledger.add(need, from, None);
        let booked = booked.is_some();
        self.promises.push(Promise {
            to: entry.work,
            kept: Kept { ledger, booked },
        });
    }

    /// What has to end before `need` of `entry` fits: builds, the largest
    /// first, so that few do. A claim fits on a machine without them. Work that
    /// passed it once it was overdue counts as staying for good and ends last:
    /// nothing more may pass on the strength of its end.
    fn exits_for(&self, entry: &Waiting, need: &Need) -> Exits<'a> {
        let (mut endless, mut left): (Vec<Placed>, Vec<Placed>) =
            (self.placed.iter()).partition(|other| other.until.is_none() || other.passed(entry));
        let held = |other: &Placed| other.need.demand.memory.likely.highest();
        endless.sort_by_key(|other| (other.passed(entry), Reverse(held(other))));
        let mut waits_for = Vec::new();
        while let Some(first) = endless.first() {
            let mut ledger = Ledger::new(self.room);
            endless
                .iter()
                .for_each(|other| ledger.add(other.need, 0, None));
            if ledger.fits_in_the_end(need) {
                break;
            }
            match first.until {
                Some(_) => left.push(*first),
                None => waits_for.push(first.work),
            }
            endless.remove(0);
        }
        left.extend(endless.into_iter().map(|other| Placed {
            until: None,
            ..other
        }));
        Exits { waits_for, left }
    }
}

#[cfg(test)]
mod tests;
