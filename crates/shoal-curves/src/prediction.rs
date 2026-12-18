//! What a running run still needs per unit of concurrency, predicted from
//! the earlier runs of its key whose curves match its own so far.
//! `docs/design/queue.md` gives the rule under Prediction.
use std::time::Duration;

use crate::curve::{Curve, Step};
use crate::profile::Profile;

mod before_start;
mod forecast;
mod rest;
mod shortfall;
mod warping;
pub use before_start::waiting_profile;
pub use forecast::Forecast;
pub use rest::Rest;
use shortfall::Shortfall;
use warping::Warping;

/// The fewest earlier runs with a curve a key needs for a prediction.
pub const MIN_EARLIER_RUNS: usize = 3;

/// The most earlier runs a prediction reads.
pub const MAX_NEIGHBOURS: usize = 5;

/// The fewest steps with a reading a running run needs before its curve
/// says which earlier runs it resembles.
pub const MIN_MATCHED_STEPS: usize = 3;

/// The mean distance per matched step within which an earlier run is a
/// neighbour. A distance of 0.35 is memory or cores per unit about 1.4
/// times apart at each step.
pub const NEIGHBOUR_DISTANCE: f64 = 0.35;

/// The share of an earlier run's length its curve is widened by on each
/// side of a step, at least one step.
const WIDENING: usize = 20;

/// What a running run is predicted to need from now on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prediction {
    /// The highest memory one unit of concurrency is predicted to cost
    /// from now on, in bytes.
    pub per_unit: u64,
    /// How many earlier runs the prediction read.
    pub neighbours: usize,
    /// The most bytes its key's latest runs used beyond their predictions,
    /// none while too few of them were predicted to tell.
    pub missed_by: Option<u64>,
}

impl Prediction {
    /// The bytes it adds for how far its key's predictions miss: what they
    /// missed by, else `estimate_margin`, the margin of its key's estimate.
    pub fn margin(&self, estimate_margin: u64) -> u64 {
        self.missed_by.unwrap_or(estimate_margin)
    }

    /// The bytes the run is predicted to need at most from now on, running
    /// `units` at once, with its [margin](Self::margin).
    pub fn memory(&self, units: u32, estimate_margin: u64) -> u64 {
        (self.per_unit.saturating_mul(u64::from(units.max(1))))
            .saturating_add(self.margin(estimate_margin))
    }
}

/// Matches a running run's curve so far against the earlier runs of its key,
/// one step at a time.
#[derive(Debug, Clone)]
pub struct Matcher {
    earlier: Vec<Earlier>,
    /// The step of the running run's curve, whose doubling merges its
    /// steps, so the matching starts over.
    step: Duration,
    /// How many steps of the running run's curve it matched.
    matched: usize,
    /// How many of those held a reading.
    points: usize,
    /// How far its key's latest runs used more than predicted, as
    /// [`Prediction::missed_by`] says.
    missed_by: Option<u64>,
    prediction: Option<Prediction>,
    shortfall: Shortfall,
}

/// An earlier run as the matching reads it.
#[derive(Debug, Clone)]
struct Earlier {
    /// How long each of its steps lasts.
    step: Duration,
    /// Its steps that hold a reading.
    points: Vec<Point>,
    /// Each point's cost per unit widened in time: the highest over a
    /// window around it.
    widened: Vec<u64>,
    warping: Warping,
}

/// What one unit of concurrency held and used in a step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Point {
    /// Bytes per unit.
    per_unit: u64,
    /// Cores per unit, none where nothing read the CPU.
    cores: Option<f64>,
}

/// Below this many bytes per unit, the matching tells memory apart no
/// further, so readings near nothing do not dominate the distance.
const SMALLEST_DISTINCT: u64 = 1 << 20;

/// Below this many cores per unit, the matching tells CPU apart no further.
const FEWEST_DISTINCT_CORES: f64 = 0.1;

impl Point {
    fn of(step: &Step) -> Self {
        let units = step.concurrency.unwrap_or(1).max(1);
        Self {
            per_unit: step.memory / u64::from(units),
            cores: (step.millicores)
                .map(|millicores| f64::from(millicores) / 1000.0 / f64::from(units)),
        }
    }

    /// How far apart two steps are: their memory per unit and, where both
    /// read them, their cores per unit, each on a log scale. A build that
    /// reads no jobserver runs a job on each core at one unit, so a
    /// difference of cores would outweigh any of memory.
    pub(crate) fn distance(&self, other: &Self) -> f64 {
        let log = |bytes: u64| (bytes.max(SMALLEST_DISTINCT) as f64).ln();
        let memory = (log(self.per_unit) - log(other.per_unit)).abs();
        let log_cores = |cores: f64| cores.max(FEWEST_DISTINCT_CORES).ln();
        let cpu = match (self.cores, other.cores) {
            (Some(own), Some(other)) => (log_cores(own) - log_cores(other)).abs(),
            _ => 0.0,
        };
        memory + cpu
    }
}

impl Matcher {
    /// A matcher against the curves of the `earlier` runs of the key, none
    /// where fewer than [`MIN_EARLIER_RUNS`] hold a reading. The
    /// `shortfalls` of the key's latest predicted runs set its predictions'
    /// margin.
    pub fn new<'a>(
        earlier: impl IntoIterator<Item = &'a Curve>,
        shortfalls: impl IntoIterator<Item = u64>,
    ) -> Option<Self> {
        let earlier: Vec<Earlier> = (earlier.into_iter())
            .map(|curve| {
                let points = curve.steps().iter().flatten().map(Point::of).collect();
                (curve.step(), points)
            })
            .filter(|(_, points): &(Duration, Vec<Point>)| !points.is_empty())
            .map(|(step, points)| Earlier::new(step, points))
            .collect();
        (earlier.len() >= MIN_EARLIER_RUNS).then_some(Self {
            earlier,
            step: Duration::ZERO,
            matched: 0,
            points: 0,
            missed_by: shortfall::most_of(shortfalls),
            prediction: None,
            shortfall: Shortfall::default(),
        })
    }

    /// How many earlier runs it compares the run with.
    pub fn earlier_runs(&self) -> usize {
        self.earlier.len()
    }

    /// Match the steps of the run's curve `so_far` that it has not matched,
    /// but for the last, which may still be filling.
    pub fn follow(&mut self, so_far: &Curve) {
        if so_far.step() != self.step {
            self.restart(so_far.step());
        }
        let complete = so_far.steps().len().saturating_sub(1);
        let unmatched = so_far
            .steps()
            .get(self.matched..complete)
            .unwrap_or_default();
        for (offset, step) in unmatched.iter().enumerate() {
            let Some(step) = step else { continue };
            let index = u32::try_from(self.matched + offset).unwrap_or(u32::MAX);
            self.shortfall.compare((self.step * index, self.step), step);
            let point = Point::of(step);
            for earlier in &mut self.earlier {
                earlier.warping.advance(&point, &earlier.points);
            }
            self.points += 1;
            self.prediction = self.predict();
            if let Some(prediction) = self.prediction {
                self.shortfall.predicted(prediction.per_unit);
            }
        }
        self.matched = self.matched.max(complete);
        if let Some(Some(filling)) = so_far.steps().get(complete) {
            let index = u32::try_from(complete).unwrap_or(u32::MAX);
            self.shortfall
                .compare_filling((self.step * index, self.step), filling);
        }
    }

    /// Compare the steps of the run's final `curve` that end after the
    /// steps compared so far with what the run was predicted to need.
    /// `curve` starts `lag` after the curve the matcher followed.
    pub fn end(&mut self, curve: &Curve, lag: Duration) {
        let length = curve.step();
        for (index, step) in curve.steps().iter().enumerate() {
            let Some(step) = step else { continue };
            let index = u32::try_from(index).unwrap_or(u32::MAX);
            self.shortfall
                .compare_filling((lag + length * index, length), step);
        }
    }

    fn restart(&mut self, step: Duration) {
        self.step = step;
        self.matched = 0;
        self.points = 0;
        self.prediction = None;
        for earlier in &mut self.earlier {
            earlier.warping = Warping::default();
        }
    }

    /// What the run is predicted to need from now on, none while too few
    /// of its steps matched, no earlier run lies within
    /// [`NEIGHBOUR_DISTANCE`], or the run has run past the end of every
    /// neighbour.
    pub fn prediction(&self) -> Option<Prediction> {
        self.prediction
    }

    /// The most bytes a step of the run used beyond the least it was
    /// predicted to need before that step; none before its first
    /// prediction.
    pub fn shortfall(&self) -> Option<u64> {
        self.shortfall.most()
    }

    /// What one unit of the run's concurrency is predicted to cost in each
    /// step from now until its neighbours end, none where
    /// [`Self::prediction`] predicts nothing.
    pub fn rest(&self) -> Option<Rest> {
        let prediction = self.prediction?;
        let neighbours = self.neighbours()?;
        let ahead = (neighbours.iter()).map(|neighbour| neighbour.ahead());
        Some(Rest::of_neighbours(ahead.collect(), prediction.per_unit))
    }

    fn predict(&self) -> Option<Prediction> {
        let neighbours = self.neighbours()?;
        Some(Prediction {
            per_unit: highest_median(&rests(&neighbours)),
            neighbours: neighbours.len(),
            missed_by: self.missed_by,
        })
    }

    /// The closest earlier runs within [`NEIGHBOUR_DISTANCE`], each with
    /// the point the run reached in it, none while too few of its steps
    /// matched, no earlier run is close enough, or the run has run past the
    /// end of every one.
    fn neighbours(&self) -> Option<Vec<Neighbour<'_>>> {
        if self.points < MIN_MATCHED_STEPS {
            return None;
        }
        let mut reached: Vec<(f64, Neighbour<'_>)> = (self.earlier.iter())
            .filter_map(|earlier| {
                let (at, distance) = earlier.warping.reached()?;
                (distance <= NEIGHBOUR_DISTANCE).then_some((distance, Neighbour { earlier, at }))
            })
            .collect();
        reached.sort_by(|(one, _), (other, _)| one.total_cmp(other));
        reached.truncate(MAX_NEIGHBOURS);
        let past_end = |(_, neighbour): &(f64, Neighbour<'_>)| {
            neighbour.at + 1 == neighbour.earlier.points.len()
                && self.points > neighbour.earlier.points.len()
        };
        if reached.iter().all(past_end) {
            return None;
        }
        Some(
            reached
                .into_iter()
                .map(|(_, neighbour)| neighbour)
                .collect(),
        )
    }
}

/// An earlier run close to the running one, and the point of it the
/// running run has reached.
struct Neighbour<'a> {
    earlier: &'a Earlier,
    at: usize,
}

impl Neighbour<'_> {
    /// Its widened cost per unit from the point reached on.
    fn rest(&self) -> &[u64] {
        &self.earlier.widened[self.at..]
    }

    /// Its widened cost per unit from the point reached on, in steps of
    /// time from now.
    fn ahead(&self) -> Profile {
        Profile::of_steps(self.rest().iter().copied(), self.earlier.step)
    }
}

fn rests<'a>(neighbours: &'a [Neighbour<'_>]) -> Vec<&'a [u64]> {
    neighbours.iter().map(Neighbour::rest).collect()
}

impl Earlier {
    fn new(step: Duration, points: Vec<Point>) -> Self {
        let costs: Vec<u64> = points.iter().map(|point| point.per_unit).collect();
        let widened = widened(&costs);
        Self {
            step,
            points,
            widened,
            warping: Warping::default(),
        }
    }
}

/// Each of a run's `values`, raised to the highest within a window of a
/// [`WIDENING`]th of the run's length on each side.
fn widened(values: &[u64]) -> Vec<u64> {
    let window = (values.len() / WIDENING).max(1);
    (0..values.len())
        .map(|at| {
            let around = &values[at.saturating_sub(window)..(at + window + 1).min(values.len())];
            around.iter().copied().max().unwrap_or(0)
        })
        .collect()
}

/// The highest, over the steps ahead, of the median across `ahead` of each
/// step's cost. Each neighbour counts only while it has steps left.
fn highest_median(ahead: &[&[u64]]) -> u64 {
    let longest = ahead.iter().map(|rest| rest.len()).max().unwrap_or(0);
    let medians =
        (0..longest).map(|step| median(ahead.iter().filter_map(|rest| rest.get(step).copied())));
    medians.flatten().max().unwrap_or(0)
}

/// The median of `costs`, the higher middle one where their count is even;
/// none without any.
fn median(costs: impl Iterator<Item = u64>) -> Option<u64> {
    let mut costs: Vec<u64> = costs.collect();
    costs.sort_unstable();
    costs.get(costs.len() / 2).copied()
}

#[cfg(test)]
mod tests;
