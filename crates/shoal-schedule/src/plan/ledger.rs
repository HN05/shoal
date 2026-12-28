//! What placed work holds and uses in each step from now.
use std::{collections::BTreeMap, time::Duration};

use shoal_curves::{Band, Demand, PROFILE_STEP, PROFILE_STEPS, Profile};

use super::{Change, Limit, Need, Room};

/// The steps a ledger tells apart, a day. Work expected to end after them
/// counts as work without a known end.
const MOST_STEPS: usize = 12 * PROFILE_STEPS;

/// The work placed so far, step by step, and what it holds past the last
/// step for good.
#[derive(Debug, Clone)]
pub(super) struct Ledger {
    room: Room,
    total: Steps<Total>,
    /// The room above their likely memory that the runs of each change need.
    /// They may miss together, so theirs add up in full.
    changes: BTreeMap<Change, Steps<u64>>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Total {
    likely: u64,
    /// The squares of the rooms that miss independently of one another.
    squares: u128,
    /// The sum of the rooms.
    rooms: u64,
    millicores: u64,
}

/// Room kept for one entry, which work may only take if it could then have
/// it for good.
#[derive(Debug, Clone)]
pub(super) struct Kept {
    pub(super) ledger: Ledger,
    /// Whether the entry has a booking, which later starts are placed beside
    /// anyway, so only work that starts now can delay it.
    pub(super) booked: bool,
}

/// What one run takes in one step.
#[derive(Debug, Clone, Copy)]
struct Amount {
    likely: u64,
    room: u64,
    millicores: u64,
}

#[derive(Debug, Clone, Default)]
struct Steps<T> {
    steps: Vec<T>,
    after: T,
}

impl<T: Copy> Steps<T> {
    fn at(&self, step: usize) -> T {
        self.steps.get(step).copied().unwrap_or(self.after)
    }

    fn grow(&mut self, steps: usize) {
        if self.steps.len() < steps {
            self.steps.resize(steps, self.after);
        }
    }
}

/// How many steps from its start `lasts` spans, none without a known end.
pub(super) fn steps(lasts: Option<Duration>) -> Option<usize> {
    let steps = lasts?.as_millis().div_ceil(PROFILE_STEP.as_millis());
    let steps = usize::try_from(steps).ok()?.max(1);
    (steps <= MOST_STEPS).then_some(steps)
}

/// Where a run cannot be, and whether a later start could avoid it.
struct Conflict {
    limit: Limit,
    step: usize,
    retry_from: Option<usize>,
}

impl Ledger {
    pub(super) fn new(room: Room) -> Self {
        Self {
            room,
            total: Steps::default(),
            changes: BTreeMap::new(),
        }
    }

    /// Count `need` from the step `from` until `until`, for good without one.
    pub(super) fn add(&mut self, need: &Need, from: usize, until: Option<usize>) {
        let until = until.filter(|until| *until <= 2 * MOST_STEPS);
        let grown = until.unwrap_or(from + told_apart(need));
        let mut alone = Steps::default();
        let rooms = match need.change {
            Some(change) => self.changes.entry(change).or_default(),
            None => &mut alone,
        };
        self.total.grow(grown);
        rooms.grow(self.total.steps.len());
        let cells = self.total.steps.iter_mut().zip(&mut rooms.steps);
        for (step, (total, room)) in cells
            .enumerate()
            .take(until.unwrap_or(usize::MAX))
            .skip(from)
        {
            total.add(amount(need, step - from), room);
        }
        if until.is_none() {
            let last = amount(need, usize::MAX);
            self.total.after.add(last, &mut rooms.after);
        }
    }

    /// The earliest step from which `need` fits until its end beside
    /// everything placed, and for good in each of `promises`; none where it
    /// does not before work without a known end goes.
    pub(super) fn earliest<'a>(
        &self,
        need: &Need,
        promises: impl Iterator<Item = &'a Kept> + Clone,
    ) -> Earliest {
        let least = least(need);
        let mut from = 0;
        let mut first = None;
        loop {
            let own = self.conflict(need, &least, from, steps(need.lasts));
            let conflict = own.map(|conflict| (conflict, None)).or_else(|| {
                let kept = promises.clone().enumerate();
                kept.filter(|(_, kept)| from == 0 || !kept.booked)
                    .find_map(|(index, kept)| {
                        let conflict = kept.ledger.conflict(need, &least, from, None)?;
                        Some((conflict, Some(index)))
                    })
            });
            let Some((conflict, promise)) = conflict else {
                return Earliest::From(from, first);
            };
            let Some(next) = conflict.retry_from else {
                return Earliest::Never { promise };
            };
            first.get_or_insert(conflict.limit);
            from = next;
            // A step without room for one start mostly has none for the next.
            if promise.is_none() {
                from = self.past(need, conflict.step, from);
            }
        }
    }

    /// The first start from `from` on that `step` has room for.
    fn past(&self, need: &Need, step: usize, from: usize) -> usize {
        let total = self.total.at(step);
        let room = self.rooms(need).map_or(0, |rooms| rooms.at(step));
        let lasts = steps(need.lasts).unwrap_or(usize::MAX);
        let fits = |from: &usize| {
            let own = step - from;
            own >= lasts || (total.limit(amount(need, own), room, &self.room)).is_none()
        };
        (from..=step).find(fits).unwrap_or(from.max(step + 1))
    }

    /// Whether `need` fits beside what is held for good.
    pub(super) fn fits_in_the_end(&self, need: &Need) -> bool {
        let end = steps(need.lasts).unwrap_or(usize::MAX);
        let last = told_apart(need).min(end - 1);
        let rooms = self.rooms(need).map_or(0, |rooms| rooms.after);
        (0..=last).all(|step| {
            (self
                .total
                .after
                .limit(amount(need, step), rooms, &self.room))
            .is_none()
        })
    }

    /// Whether `need` fits from now until its end, and for good in each of
    /// `promises`.
    pub(super) fn fits_now<'a>(
        &self,
        need: &Need,
        mut promises: impl Iterator<Item = &'a Kept>,
    ) -> bool {
        let rooms = self.rooms(need).map_or(0, |rooms| rooms.at(0));
        let first = amount(need, 0);
        // Most entries of a long queue already fail here.
        if self.total.at(0).limit(first, rooms, &self.room).is_some() {
            return false;
        }
        let least = least(need);
        self.conflict(need, &least, 0, steps(need.lasts)).is_none()
            && promises.all(|kept| kept.ledger.conflict(need, &least, 0, None).is_none())
    }

    /// `need` with no more above its likely memory than what is held for good
    /// leaves, and no more CPU. Gives the bytes missing where that leaves too
    /// little for its likely memory.
    pub(super) fn capped(&self, need: &Need) -> Result<Need, u64> {
        let end = steps(need.lasts).unwrap_or(usize::MAX);
        let told_apart = told_apart(need);
        let change = self.rooms(need).map_or(0, |rooms| rooms.after);
        let total = &self.total.after;
        let mut short = 0;
        let mut cap = |step: usize| {
            let amount = amount(need, step);
            if step >= end {
                return amount;
            }
            let likely = total.likely.saturating_add(amount.likely);
            short = short.max(likely.saturating_sub(self.room.memory));
            total.at_most(amount, change, &self.room)
        };
        let steps: Vec<Amount> = (0..told_apart).map(&mut cap).collect();
        let after = cap(told_apart);
        if short > 0 {
            return Err(short);
        }
        let profile =
            |of: fn(&Amount) -> u64| Profile::new(steps.iter().map(of).collect(), of(&after));
        let millicores = need.demand.millicores.as_ref().map(|_| {
            let likely = profile(|amount| amount.millicores);
            Band {
                high: likely.clone(),
                likely,
            }
        });
        Ok(Need {
            demand: Demand {
                memory: Band {
                    likely: profile(|amount| amount.likely),
                    high: profile(|amount| amount.likely + amount.room),
                },
                millicores,
            },
            ..need.clone()
        })
    }

    /// The last step in which `need` does not fit when it starts at `from`
    /// and lasts `lasts` steps, for good without a number.
    fn conflict(
        &self,
        need: &Need,
        least: &Amount,
        from: usize,
        lasts: Option<usize>,
    ) -> Option<Conflict> {
        let known = self.total.steps.len();
        let same_after = known.max(from + told_apart(need)) + 1;
        let end = lasts.map_or(same_after, |lasts| same_after.min(from + lasts));
        let rooms = self.rooms(need);
        (from..end).rev().find_map(|step| {
            let total = self.total.at(step);
            let room = rooms.map_or(0, |rooms| rooms.at(step));
            let limit = total.limit(amount(need, step - from), room, &self.room)?;
            // What is held for good is there for every later start too.
            let retry_from = (step < known).then(|| match total.limit(*least, room, &self.room) {
                Some(_) => step + 1,
                None => from + 1,
            });
            Some(Conflict {
                limit,
                step,
                retry_from,
            })
        })
    }

    fn rooms(&self, need: &Need) -> Option<&Steps<u64>> {
        self.changes.get(&need.change?)
    }
}

/// Where a run first fits.
#[derive(Debug, Clone, Copy)]
pub(super) enum Earliest {
    /// From this step, and what keeps it from starting now if it is later.
    From(usize, Option<Limit>),
    /// Not before work without a known end goes, or not without breaking
    /// this promise.
    Never { promise: Option<usize> },
}

impl Total {
    /// Count `amount` beside `room`, which the runs of its change need.
    fn add(&mut self, amount: Amount, room: &mut u64) {
        self.squares = self.squares_with(amount.room, *room);
        self.rooms = self.rooms.saturating_add(amount.room);
        *room = room.saturating_add(amount.room);
        self.likely = self.likely.saturating_add(amount.likely);
        self.millicores = self.millicores.saturating_add(amount.millicores);
    }

    fn squares_with(&self, own: u64, change: u64) -> u128 {
        let square = |room: u64| u128::from(room) * u128::from(room);
        let more = square(change.saturating_add(own)) - square(change);
        self.squares.saturating_add(more)
    }

    /// `amount` with only as much of its room and CPU as fits, once its likely
    /// memory does.
    fn at_most(&self, amount: Amount, change: u64, room: &Room) -> Amount {
        let millicores = room.millicores.map_or(amount.millicores, |most| {
            amount.millicores.min(most.saturating_sub(self.millicores))
        });
        let with = |room| Amount {
            room,
            millicores,
            ..amount
        };
        let fits = |own: u64| self.limit(with(own), change, room) != Some(Limit::Margin);
        let left = (room.memory.saturating_add(room.swap))
            .saturating_sub(self.likely.saturating_add(amount.likely));
        let most = amount.room.min(left);
        if fits(most) {
            return with(most);
        }
        let (mut fitting, mut over) = (0, most);
        while over - fitting > 1 {
            let middle = fitting + (over - fitting) / 2;
            match fits(middle) {
                true => fitting = middle,
                false => over = middle,
            }
        }
        with(fitting)
    }

    fn limit(&self, amount: Amount, change: u64, room: &Room) -> Option<Limit> {
        let likely = self.likely.saturating_add(amount.likely);
        if likely > room.memory {
            return Some(Limit::Memory);
        }
        let left = room.memory.saturating_add(room.swap) - likely;
        let squares = self.squares_with(amount.room, change);
        let rooms = self.rooms.saturating_add(amount.room);
        if room.shared.exceed(squares, rooms, left) {
            return Some(Limit::Margin);
        }
        let millicores = self.millicores.saturating_add(amount.millicores);
        (room.millicores.is_some_and(|most| millicores > most)).then_some(Limit::Cpu)
    }
}

/// How many steps from its start `need` tells apart.
fn told_apart(need: &Need) -> usize {
    let memory = [&need.demand.memory.likely, &need.demand.memory.high];
    let millicores = need.demand.millicores.as_ref().map(|band| &band.likely);
    (memory.into_iter().chain(millicores))
        .map(|profile| profile.len())
        .max()
        .unwrap_or(0)
}

fn amount(need: &Need, step: usize) -> Amount {
    let memory = &need.demand.memory;
    let likely = memory.likely.at(step);
    Amount {
        likely,
        room: memory.high.at(step).saturating_sub(likely),
        millicores: (need.demand.millicores.as_ref()).map_or(0, |band| band.likely.at(step)),
    }
}

/// The least of each amount that `need` takes in any step.
fn least(need: &Need) -> Amount {
    let end = steps(need.lasts).unwrap_or(usize::MAX);
    let last = told_apart(need).min(end - 1);
    let amounts = (0..=last).map(|step| amount(need, step));
    let least = amounts.reduce(|one, other| Amount {
        likely: one.likely.min(other.likely),
        room: one.room.min(other.room),
        millicores: one.millicores.min(other.millicores),
    });
    least.unwrap_or_else(|| amount(need, 0))
}
