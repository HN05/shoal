//! What waiting builds are forecast to need, worked out ahead of the pass
//! that plans them. A pass reads what is there and never waits for more.
//! `docs/design/queue.md` gives the rules under Planned starts.
use std::{collections::HashMap, time::Duration};

use shoal_curves::{Band, Demand, Outlook, Profile};
use shoal_daemon_base::run_usage::{Asked, RunKey};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::time::UnixTime;
use shoal_schedule::plan::{Need, times_differ};

/// A build starts once it has room for one job, and gets more as the measured
/// room allows.
const JOBS_AT_START: u32 = 1;

/// How much of the room a forecast leaves above likely memory planned starts
/// keep, in percent.
const MARGIN: u64 = 100;

/// How long a forecast waits for more runs to end before it is made again.
const SETTLES: Duration = Duration::from_secs(5);

const RETRY: Duration = Duration::from_secs(60);

/// The runs that share a forecast.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RunOf {
    pub repository: RepositoryId,
    pub key: RunKey,
    pub arguments: Option<bool>,
}

impl RunOf {
    pub fn asked(&self) -> Asked<'_> {
        Asked {
            key: &self.key,
            arguments: self.arguments,
        }
    }
}

/// What the earlier runs of a build tell of it.
#[derive(Debug, Clone)]
pub struct Foretold {
    pub need: Need,
    /// How long it is expected to take.
    pub takes: Option<Duration>,
}

impl Foretold {
    /// From now on at `jobs`; none where nothing foretells the run.
    pub fn at(outlook: &Outlook, jobs: u32) -> Option<Self> {
        let Outlook::Expected(expected) = outlook else {
            return None;
        };
        let end = expected.end(jobs);
        let demand = expected.demand(jobs);
        Some(Self {
            need: Need {
                demand: Demand {
                    memory: with_margin(demand.memory, MARGIN),
                    ..demand
                },
                lasts: end.late,
                change: None,
            },
            takes: end.likely.or(end.late),
        })
    }

    pub fn before_start(outlook: &Outlook) -> Option<Self> {
        Self::at(outlook, JOBS_AT_START)
    }

    fn differs(&self, other: &Self) -> bool {
        self.need.differs(&other.need) || times_differ(self.takes, other.takes)
    }
}

/// `memory` with `percent` of its room above likely demand.
fn with_margin(memory: Band, percent: u64) -> Band {
    let Band { likely, high } = memory;
    let kept = |likely: u64, high: u64| {
        let room = u128::from(high.saturating_sub(likely)) * u128::from(percent) / 100;
        likely.saturating_add(u64::try_from(room).unwrap_or(u64::MAX))
    };
    let steps = 0..likely.len().max(high.len());
    let steps = steps.map(|step| kept(likely.at(step), high.at(step)));
    let after = kept(likely.at(usize::MAX), high.at(usize::MAX));
    Band {
        high: Profile::new(steps.collect(), after),
        likely,
    }
}

/// What is known of a waiting build.
#[derive(Debug, Clone, Copy)]
pub enum Known<'a> {
    /// No forecast was made yet, which says nothing of what it needs.
    NotYet,
    /// Its forecast found no earlier runs to go by.
    Unfamiliar,
    Foretold(&'a Foretold),
}

impl Known<'_> {
    pub fn foretold(&self) -> Option<&Foretold> {
        match self {
            Self::Foretold(foretold) => Some(foretold),
            Self::NotYet | Self::Unfamiliar => None,
        }
    }
}

/// How current what is known of a waiting build is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Age {
    pub made: Option<UnixTime>,
    /// When making a newer one failed.
    pub failed: Option<UnixTime>,
}

/// The forecasts of the builds that wait.
#[derive(Debug, Default)]
pub struct Forecasts {
    kept: HashMap<RunOf, Kept>,
}

#[derive(Debug, Default)]
struct Kept {
    /// Its first build's place in the queue's order.
    place: usize,
    made: Option<Made>,
    outdated: Option<Outdated>,
    failed: Option<UnixTime>,
}

#[derive(Debug)]
struct Made {
    at: UnixTime,
    foretold: Option<Foretold>,
    /// The one that last woke admission, where that was an earlier one.
    woke_by: Option<Option<Foretold>>,
}

/// Runs that a forecast doesn't know ended.
#[derive(Debug, Clone, Copy)]
struct Outdated {
    since: UnixTime,
    /// Runs of its own key among them.
    own: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Urgency {
    Missing,
    OwnRuns,
    OtherRuns,
}

impl Kept {
    fn due(&self, now: UnixTime) -> Option<Urgency> {
        if self.failed.is_some_and(|failed| now < failed + RETRY) {
            return None;
        }
        if self.made.is_none() {
            return Some(Urgency::Missing);
        }
        let outdated = self.outdated.filter(|runs| now >= runs.since + SETTLES)?;
        Some(match outdated.own {
            true => Urgency::OwnRuns,
            false => Urgency::OtherRuns,
        })
    }
}

impl Forecasts {
    /// Keep the forecasts of `waiting`, the builds that wait in the queue's
    /// order. A pooled job belongs to them until its bid is settled.
    pub fn keep<'a>(&mut self, waiting: impl IntoIterator<Item = &'a RunOf>) {
        let mut kept: HashMap<RunOf, Kept> = HashMap::new();
        for of in waiting {
            if kept.contains_key(of) {
                continue;
            }
            let place = kept.len();
            let before = self.kept.remove(of).unwrap_or_default();
            kept.insert(of.clone(), Kept { place, ..before });
        }
        self.kept = kept;
    }

    /// A run of `ended` was recorded, which every forecast of its repository
    /// may read.
    pub fn recorded(&mut self, ended: &RunOf, now: UnixTime) {
        let of_repository =
            (self.kept.iter_mut()).filter(|(of, _)| of.repository == ended.repository);
        for (of, kept) in of_repository {
            let outdated = kept.outdated.get_or_insert(Outdated {
                since: now,
                own: false,
            });
            outdated.own |= of.key == ended.key;
        }
    }

    /// The forecast to make next, from the runs recorded by now. Its maker
    /// reports back with [`made`](Self::made) or [`failed`](Self::failed)
    /// before it asks for another.
    pub fn next(&mut self, now: UnixTime) -> Option<RunOf> {
        let due = (self.kept.iter_mut())
            .filter_map(|(of, kept)| Some(((kept.due(now)?, kept.place), of, kept)));
        let (_, of, kept) = due.min_by_key(|(order, _, _)| *order)?;
        kept.outdated = None;
        Some(of.clone())
    }

    /// Returns whether admission should plan again for it.
    pub fn made(&mut self, of: &RunOf, now: UnixTime, foretold: Option<Foretold>) -> bool {
        let Some(kept) = self.kept.get_mut(of) else {
            return false;
        };
        kept.failed = None;
        let woke_by = (kept.made.take()).map(|made| made.woke_by.unwrap_or(made.foretold));
        let wakes = match (&woke_by, &foretold) {
            (Some(Some(before)), Some(foretold)) => before.differs(foretold),
            (Some(None), None) => false,
            _ => true,
        };
        kept.made = Some(Made {
            at: now,
            foretold,
            woke_by: woke_by.filter(|_| !wakes),
        });
        wakes
    }

    /// What was known stays so until a retry succeeds.
    pub fn failed(&mut self, of: &RunOf, now: UnixTime) {
        if let Some(kept) = self.kept.get_mut(of) {
            kept.failed = Some(now);
            kept.outdated.get_or_insert(Outdated {
                since: now,
                own: true,
            });
        }
    }

    pub fn known(&self, of: &RunOf) -> Known<'_> {
        let made = self.kept.get(of).and_then(|kept| kept.made.as_ref());
        match made.map(|made| &made.foretold) {
            None => Known::NotYet,
            Some(None) => Known::Unfamiliar,
            Some(Some(foretold)) => Known::Foretold(foretold),
        }
    }

    pub fn age(&self, of: &RunOf) -> Age {
        let kept = self.kept.get(of);
        Age {
            made: kept.and_then(|kept| Some(kept.made.as_ref()?.at)),
            failed: kept.and_then(|kept| kept.failed),
        }
    }
}

#[cfg(test)]
mod tests;
