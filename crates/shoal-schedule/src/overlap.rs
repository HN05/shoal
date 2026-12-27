//! Whether runs that share memory through swap get more done together than
//! they would in turn. `docs/design/protection.md` gives the rule under
//! Overlap.

use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};

use shoal_ids::queue_entry_ids::QueueEntryId;

use crate::pressure::{Flow, STALL_WINDOW};

/// How many of the latest overlaps decide whether to plan another.
pub const KEPT: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlap {
    /// The runs kept their pace, and what the kernel evicted stayed out.
    Helps,
    /// The runs lost their pace, and what the kernel evicted came back.
    Hurts,
    Unknown(Unclear),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unclear {
    /// Nothing tells how fast the same runs were while memory was to spare.
    Pace,
    /// The kernel's counts are missing, or cover too short a time.
    Paging,
    /// Pace and paging disagree, as where a run entered another phase.
    Disagree,
}

/// The CPU time a run had spent since it started. Pace counts only what it
/// spent in user mode: reclaim, page faults and zram's compression are system
/// time, which thrashing raises.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spent {
    /// When it was read, which may be seconds before the sample.
    pub at: Instant,
    pub user: Duration,
    pub total: Duration,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Run {
    pub spent: Option<Spent>,
    /// The cores that earlier runs like it used over the next
    /// [`STALL_WINDOW`], in user and system mode. None where the run's own
    /// readings foretell that, which swap may have slowed already.
    pub expected: Option<f64>,
}

pub type Runs = BTreeMap<QueueEntryId, Run>;

/// What the kernel counted for the machine, and for Shoal's work where that
/// has a limit of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flows {
    pub host: Flow,
    pub work: Option<Flow>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub at: Instant,
    /// The runs that run, without the paused ones.
    pub runs: Runs,
    /// The cores the machine has.
    pub cores: f64,
    pub flows: Option<Flows>,
    /// Whether memory was short, none while that is unknown.
    pub short: Option<bool>,
}

/// What the runs did while memory was short.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    pub overlap: Overlap,
    /// Their speed as a share of what it was while memory was to spare.
    pub pace: Option<f64>,
    /// Whether most of what the kernel evicted came back.
    pub reads_back: Option<bool>,
    /// How many ran. One alone shares memory with no other.
    pub runs: usize,
}

/// The latest values, over the time the kernel's stall average covers.
#[derive(Debug)]
struct Window<T>(VecDeque<(Instant, T)>);

impl<T> Default for Window<T> {
    fn default() -> Self {
        Self(VecDeque::new())
    }
}

impl<T> Window<T> {
    fn push(&mut self, at: Instant, value: T) {
        self.0.push_back((at, value));
        while (self.0.get(1)).is_some_and(|(next, _)| at.duration_since(*next) >= STALL_WINDOW) {
            self.0.pop_front();
        }
    }

    /// The first and the latest, once they are a window apart.
    fn ends(&self) -> Option<(&T, &T)> {
        let ((from, first), (to, last)) = (self.0.front()?, self.0.back()?);
        (to.duration_since(*from) >= STALL_WINDOW).then_some((first, last))
    }
}

/// How fast the runs went over a time when memory was to spare.
#[derive(Debug, Clone)]
struct Stretch {
    from: Sample,
    to: Sample,
}

impl Stretch {
    fn lasts(&self) -> Duration {
        self.to.at.saturating_duration_since(self.from.at)
    }

    fn rate(&self) -> Option<f64> {
        rate(&self.from.runs, &self.to.runs)
    }

    fn in_user_mode(&self) -> impl Iterator<Item = (QueueEntryId, f64)> {
        self.to.runs.iter().filter_map(|(id, run)| {
            let (from, to) = (self.from.runs.get(id)?.spent?, run.spent?);
            let user = to.user.checked_sub(from.user)?;
            let total = to.total.checked_sub(from.total)?;
            (!total.is_zero()).then(|| (id.clone(), user.div_duration_f64(total)))
        })
    }

    /// What the runs did over some time says what they would do for about as
    /// long, so no longer than that after its end.
    fn stands(&self, at: Instant) -> bool {
        at.saturating_duration_since(self.to.at) <= self.lasts()
    }
}

/// Follows the runs from sample to sample.
#[derive(Debug, Default)]
pub struct Observer {
    /// The time memory has been to spare without a break.
    ample: Option<Stretch>,
    /// The latest such time that was long enough to measure over.
    baseline: Option<Stretch>,
    /// The samples of the same runs since memory ran short.
    short: Window<Sample>,
    /// The kernel's counts since memory ran short, which tell of the machine
    /// whatever runs come and go.
    flows: Window<Option<Flows>>,
    /// The share of its CPU time each run spent in user mode while memory was
    /// to spare, however the others came and went.
    in_user_mode: BTreeMap<QueueEntryId, f64>,
}

impl Observer {
    /// None while memory is not known to be short, so nothing overlaps.
    pub fn observe(&mut self, sample: Sample) -> Option<Seen> {
        if !self.follows(&sample.runs) {
            self.in_user_mode
                .retain(|id, _| sample.runs.contains_key(id));
            self.ample = None;
            self.baseline = None;
            self.short = Window::default();
        }
        match sample.short {
            Some(true) => {
                self.ample = None;
                Some(self.while_short(sample))
            }
            Some(false) => {
                self.forget_shortage();
                self.while_ample(sample);
                None
            }
            None => {
                self.forget_shortage();
                self.ample = None;
                None
            }
        }
    }

    fn forget_shortage(&mut self) {
        self.short = Window::default();
        self.flows = Window::default();
    }

    /// Whether every sample it keeps is of the same runs as `runs`.
    fn follows(&self, runs: &Runs) -> bool {
        let stretches = [&self.ample, &self.baseline].into_iter().flatten();
        let kept = stretches.map(|stretch| &stretch.to);
        kept.chain(self.short.0.back().map(|(_, sample)| sample))
            .all(|sample| sample.runs.keys().eq(runs.keys()))
    }

    /// A run just started has no reading for seconds, and a stretch measures
    /// from one of each run.
    fn while_ample(&mut self, sample: Sample) {
        if sample.runs.values().any(|run| run.spent.is_none()) {
            self.ample = None;
            return;
        }
        let from = match self.ample.take() {
            Some(ample) => ample.from,
            None => sample.clone(),
        };
        let ample = Stretch { from, to: sample };
        if ample.lasts() >= STALL_WINDOW {
            self.in_user_mode.extend(ample.in_user_mode());
            self.baseline = Some(ample.clone());
        }
        self.ample = Some(ample);
    }

    fn while_short(&mut self, sample: Sample) -> Seen {
        let (at, runs) = (sample.at, sample.runs.len());
        self.flows.push(at, sample.flows);
        self.short.push(at, sample);
        let reads_back = self.reads_back();
        let pace = self.pace(at);
        Seen {
            overlap: judge(runs, pace, reads_back),
            pace,
            reads_back,
            runs,
        }
    }

    fn reads_back(&self) -> Option<bool> {
        let (first, last) = self.flows.ends()?;
        let (first, last) = (first.as_ref()?, last.as_ref()?);
        let host = last.host.since(first.host)?.comes_back();
        let work = match (first.work, last.work) {
            (Some(first), Some(last)) => last.since(first)?.comes_back(),
            (None, None) => false,
            _ => return None,
        };
        Some(host || work)
    }

    fn pace(&self, at: Instant) -> Option<f64> {
        let (first, last) = self.short.ends()?;
        let before = (self.expected(first))
            .or_else(|| self.measured(at))
            .filter(|rate| *rate > 0.0)?;
        Some(rate(&first.runs, &last.runs)? / before)
    }

    fn measured(&self, at: Instant) -> Option<f64> {
        let baseline = self.baseline.as_ref()?;
        baseline.stands(at).then(|| baseline.rate())?
    }

    /// The user CPU seconds per second that earlier runs foretold at `first`
    /// for the window after it, which follow a run into its next phase.
    /// Together the runs get no more than the cores. None unless every run
    /// is foretold.
    fn expected(&self, first: &Sample) -> Option<f64> {
        let cores: f64 = first
            .runs
            .values()
            .map(|run| run.expected)
            .sum::<Option<_>>()?;
        let user: f64 = (first.runs.iter())
            .map(|(id, run)| Some(run.expected? * self.in_user_mode.get(id)?))
            .sum::<Option<_>>()?;
        Some(user * (first.cores / cores).min(1.0))
    }
}

/// The user CPU seconds per second that the runs spent together, each between
/// its own two readings. None where one lacks them, or its count fell.
fn rate(from: &Runs, to: &Runs) -> Option<f64> {
    to.iter()
        .map(|(id, to)| {
            let (from, to) = (from.get(id)?.spent?, to.spent?);
            let took = to.at.saturating_duration_since(from.at);
            let used = to.user.checked_sub(from.user)?;
            (!took.is_zero()).then(|| used.as_secs_f64() / took.as_secs_f64())
        })
        .sum()
}

/// `runs` runs at `pace` get more done together than one fewer at full pace,
/// which is what stopping one of them would leave.
fn judge(runs: usize, pace: Option<f64>, reads_back: Option<bool>) -> Overlap {
    let runs = runs as f64;
    let Some(pace) = pace else {
        return Overlap::Unknown(Unclear::Pace);
    };
    let Some(reads_back) = reads_back else {
        return Overlap::Unknown(Unclear::Paging);
    };
    match (pace * runs > runs - 1.0, reads_back) {
        (true, false) => Overlap::Helps,
        (false, true) => Overlap::Hurts,
        _ => Overlap::Unknown(Unclear::Disagree),
    }
}

/// Whether admission may plan work into swap: not while `now` reads back what
/// was evicted, nor where at least half of the `latest` measured overlaps
/// hurt, each true where it did.
pub fn may_plan(now: Option<Seen>, latest: &[bool]) -> bool {
    let reads_back = now.and_then(|seen| seen.reads_back) == Some(true);
    let hurt = latest.iter().filter(|hurt| **hurt).count();
    !reads_back && (hurt == 0 || hurt * 2 < latest.len())
}

#[cfg(test)]
mod tests;
