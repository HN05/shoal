//! How much room a forecast leaves for when a phase comes and for how much
//! it takes, learned apart from how earlier forecasts missed.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::HIGH;

/// The timing margins a lesson compares, as a share of the time ahead.
pub(super) const TIMING: [f64; 6] = [0.0, 0.1, 0.25, 0.5, 1.0, 2.0];

/// The size margins a lesson compares, as a natural logarithm.
const SIZE: [f64; 6] = [0.0, 0.05, 0.1, 0.2, 0.4, 0.8];

/// The room a forecast leaves around what the earlier runs did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Margins {
    /// How much sooner or later than an earlier run's a phase may come, as
    /// a share of the time until then.
    pub(super) timing: f64,
    /// How much more than an earlier run a run may use, as a natural
    /// logarithm.
    pub(super) size: f64,
}

/// Before any forecast was measured.
const UNMEASURED: Margins = Margins {
    timing: TIMING[2],
    size: SIZE[2],
};

/// How badly each pair of margins would have forecast one run from the runs
/// before it, by timing, then size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(super) struct Losses([[f32; SIZE.len()]; TIMING.len()]);

/// The loss of missing by a hundredth, below which one pair of margins is
/// as good as another.
const NO_LOSS: f32 = 0.01;

/// What a forecast with each timing margin, but no size margin, left room
/// for in one step, and what the run reached there.
#[derive(Debug, Clone, Copy)]
pub(super) struct Check {
    /// As a natural logarithm.
    room: [f64; TIMING.len()],
    reached: f64,
    weight: f64,
}

/// Memory below which a miss tells nothing.
const LEAST_MEMORY: f64 = (1u64 << 24) as f64;

impl Check {
    pub(super) fn new(room: [f64; TIMING.len()], reached: u64) -> Self {
        let log = |bytes: f64| bytes.max(LEAST_MEMORY).ln();
        Self {
            room: room.map(log),
            reached: log(reached as f64),
            weight: 1.0,
        }
    }

    pub(super) fn weighed(self, weight: f64) -> Self {
        Self { weight, ..self }
    }

    /// How badly the forecast missed with a margin of `size`: the quantile
    /// loss, least on average where it holds with the chance [`HIGH`].
    fn loss(&self, timing: usize, size: f64) -> f64 {
        let over = self.reached - (self.room[timing] + size);
        self.weight
            * if over > 0.0 {
                HIGH * over
            } else {
                (HIGH - 1.0) * over
            }
    }
}

impl Losses {
    /// The mean loss of each pair of margins over `checks`, none without
    /// one.
    pub(super) fn of(checks: &[Check]) -> Option<Self> {
        let weight: f64 = checks.iter().map(|check| check.weight).sum();
        if weight <= 0.0 {
            return None;
        }
        let mut losses = Self::default();
        for (timing, row) in losses.0.iter_mut().enumerate() {
            for (mean, size) in row.iter_mut().zip(SIZE) {
                let sum: f64 = checks.iter().map(|check| check.loss(timing, size)).sum();
                *mean = (sum / weight) as f32;
            }
        }
        Some(losses)
    }

    fn least(&self) -> f32 {
        self.0
            .iter()
            .flatten()
            .copied()
            .fold(f32::INFINITY, f32::min)
    }
}

impl Margins {
    /// The margins that would have forecast the runs of `losses` best. Each
    /// run weighs its losses by its least, so one that no margin forecast,
    /// such as one that grew without bound, sets none for the others.
    pub(super) fn learned<'a>(losses: impl Iterator<Item = &'a Losses>) -> Self {
        let losses: Vec<&Losses> = losses.collect();
        let regret = |timing: usize, size: usize| {
            let of_run = |losses: &&Losses| losses.0[timing][size] / (losses.least() + NO_LOSS);
            losses.iter().map(of_run).sum::<f32>()
        };
        let mut best = (UNMEASURED, regret(2, 2));
        for (row, timing) in TIMING.into_iter().enumerate() {
            for (column, size) in SIZE.into_iter().enumerate() {
                let regret = regret(row, column);
                if regret < best.1 {
                    best = (Margins { timing, size }, regret);
                }
            }
        }
        best.0
    }
}
