//! When a run ends, and how likely it ends within any time.
use std::time::Duration;

/// How much longer a run is active. Pauses don't count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct End {
    /// The run ends by then with a chance of one half; none where the
    /// evidence stops short of saying.
    pub likely: Option<Duration>,
    /// The time [`Finish::by`] gives for [`HIGH`](super::HIGH), with the room
    /// in time that earlier forecasts turned out to need; none where the
    /// evidence stops short of saying, as where the runs that got this far
    /// were interrupted.
    pub late: Option<Duration>,
}

/// The chance that a run finishes within any time from now, at the jobs it
/// was asked for.
///
/// Time is the run's active time, without waits and pauses, from the end of
/// the last step the forecast followed. Before a run starts, the chances are
/// those of a run like the earlier ones, and
/// [`Evidence::unlike`](super::Evidence::unlike) says how likely it is not.
#[derive(Debug, Clone, PartialEq)]
pub struct Finish {
    slowest: Endings,
    fastest: Endings,
}

/// What the evidence says of the chance that a run finishes within some
/// time. The two are equal where it tells all. Where it tells nothing they
/// are 0 and 1, which is not the 0 and 0 of a run known to last longer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chance {
    /// The chance of the endings known to come within the time.
    pub at_least: f64,
    /// All but the chance of the courses known to last longer.
    pub at_most: f64,
}

impl Finish {
    pub(super) fn new(slowest: Endings, fastest: Endings) -> Self {
        Self { slowest, fastest }
    }

    /// The chance that the run finishes within `budget`, an ending right at
    /// it included. More time never lowers either bound.
    pub fn within(&self, budget: Duration) -> Chance {
        let at_least = self.slowest.at(budget).ended;
        Chance {
            at_least,
            at_most: (1.0 - self.fastest.at(budget).lasting).max(at_least),
        }
    }

    /// The least time within which the run finishes with a chance of at
    /// least `chance`, from 0 to 1; none where the evidence stops short of
    /// that chance. A higher chance never gives less time.
    pub fn by(&self, chance: f64) -> Option<Duration> {
        self.slowest.ended_by(chance)
    }
}

/// What one possible course of a run says of its end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Ending {
    pub(super) chance: f64,
    /// From now.
    pub(super) after: Duration,
    pub(super) kind: EndingKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum EndingKind {
    Ends,
    /// It lasts at least that long: the run it resembles was cut short.
    LastsPast,
}

/// The product-limit estimate over a run's possible endings. A course cut
/// short counts until it was. From then on, its chance goes to those that
/// last longer, or to nothing known where none does.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Endings {
    /// The earliest first.
    after: Vec<Reached>,
    /// Before the first of them.
    start: Shares,
}

/// The chances from one ending until the next.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Reached {
    after: Duration,
    shares: Shares,
}

/// What became of a run by some time. The rest is unknown.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shares {
    ended: f64,
    /// Known to last longer.
    lasting: f64,
}

/// A rounding error in a chance, which keeps no share from being reached.
const ROUNDING: f64 = 1e-9;

impl Endings {
    /// The estimate over `endings`, while a chance of `unknown` says nothing
    /// of an end.
    pub(super) fn new(mut endings: Vec<Ending>, unknown: f64) -> Self {
        // An interruption at an end's own time still counts for that end.
        endings.sort_unstable_by_key(|ending| (ending.after, ending.kind));
        // Summed from the last on, so that nothing is left after it.
        let mut known = vec![0.0; endings.len() + 1];
        for (at, ending) in endings.iter().enumerate().rev() {
            known[at] = known[at + 1] + ending.chance;
        }
        let share_lasting = |known: f64| match known > 0.0 {
            true => known / (known + unknown),
            false => 0.0,
        };
        let start = Shares {
            ended: 0.0,
            lasting: share_lasting(known[0]),
        };
        let (mut unended, mut lasting) = (1.0, start.lasting);
        let reached = |(at, ending): (usize, &Ending)| {
            let left = known[at] + unknown;
            if ending.kind == EndingKind::Ends && left > 0.0 {
                unended *= (1.0 - ending.chance / left).max(0.0);
            }
            // It only ever falls, but for rounding.
            lasting = (unended * share_lasting(known[at + 1])).min(lasting);
            Reached {
                after: ending.after,
                shares: Shares {
                    ended: 1.0 - unended,
                    lasting,
                },
            }
        };
        let after = endings.iter().enumerate().map(reached).collect();
        Self { after, start }
    }

    fn at(&self, time: Duration) -> Shares {
        let reached = self.after.partition_point(|reached| reached.after <= time);
        match reached.checked_sub(1) {
            Some(last) => self.after[last].shares,
            None => self.start,
        }
    }

    /// The time by which the run has ended with a chance of `share`; none
    /// where the chance never gets there.
    pub(super) fn ended_by(&self, share: f64) -> Option<Duration> {
        if share <= 0.0 {
            return Some(Duration::ZERO);
        }
        (self.after.iter())
            .find(|reached| reached.shares.ended >= share - ROUNDING)
            .map(|reached| reached.after)
    }
}

#[cfg(test)]
mod tests;
