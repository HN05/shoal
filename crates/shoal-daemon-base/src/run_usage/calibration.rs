use shoal_protocol::runs::{Estimate, EstimateSource, ExpectedDuration, Margin};

use super::RunStop;

/// How many of a key's latest whole runs its central prediction reads.
pub(super) const CENTRAL_RUNS: usize = 20;

/// How many of a key's latest whole runs, and of those that tell it needs
/// more, are kept for its prediction errors, each predicted from the runs
/// before it.
pub(super) const OBSERVED_RUNS: usize = 40;

/// How many prediction errors a key needs before its margin reads its own
/// rather than its family's or its repository's.
pub(super) const ENOUGH_ERRORS: usize = 10;

/// The share of a key's prediction errors its margin covers: about one run
/// in ten overruns its estimate.
const COVERED: f64 = 0.9;

/// What a run tells its key's estimate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Observation {
    /// A whole run, which needed what it reached.
    Exact(u64),
    /// A run protection stopped or the OOM killer hit past the estimate
    /// it was admitted at, which needed more than it reached.
    AtLeast(u64),
}

impl Observation {
    /// What the memory of `ran` tells. A protection stop or an OOM kill
    /// tells that it needed more only where its peak passed the estimate
    /// it was admitted at, or where it had none: protection stops by rank,
    /// not by who overran, so a run within its estimate tells nothing, as
    /// one something else cut short does.
    fn of(ran: &Ran) -> Option<Self> {
        if ran.oom_killed || ran.stop == Some(RunStop::Protection) {
            let overran = ran.estimate.is_none_or(|estimate| ran.peak > estimate);
            return overran.then_some(Self::AtLeast(ran.peak));
        }
        ran.whole.then_some(Self::Exact(ran.peak))
    }

    /// What a run that took `seconds` of its own time tells of how long
    /// its key's runs take: only a whole run, which the OOM killer did not
    /// hit, took what its key needs.
    pub(super) fn of_duration(seconds: u64, whole: bool, oom_killed: bool) -> Option<Self> {
        (whole && !oom_killed).then_some(Self::Exact(seconds))
    }

    fn exact(self) -> Option<f64> {
        match self {
            Self::Exact(peak) => Some(peak as f64),
            Self::AtLeast(_) => None,
        }
    }
}

/// What a key's runs tell, the earliest first.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct History(pub(super) Vec<Observation>);

impl History {
    /// What the latest [`OBSERVED_RUNS`] of `runs`, the earliest first,
    /// tell, which its errors read whatever else the table keeps.
    pub(super) fn latest(mut runs: Vec<Observation>) -> Self {
        let older = runs.len().saturating_sub(OBSERVED_RUNS);
        runs.drain(..older);
        Self(runs)
    }

    /// What a run of the key is predicted to use before its margin: the
    /// median of its latest whole runs, raised to the highest peak of the
    /// runs since the latest that needed more than they reached. None
    /// before either.
    pub(super) fn central(&self) -> Option<f64> {
        let floor = self.floor();
        match (median_of_latest(&self.0), floor) {
            (Some(median), Some(floor)) => Some(median.max(floor)),
            (median, floor) => median.or(floor),
        }
    }

    /// The highest peak of the runs since the latest whole one that needed
    /// more than they reached: a stopped run's lower bound, which holds
    /// until a whole run says what the key needs.
    fn floor(&self) -> Option<f64> {
        (self.0.iter().rev())
            .map_while(|run| match run {
                Observation::AtLeast(peak) => Some(*peak as f64),
                Observation::Exact(_) => None,
            })
            .reduce(f64::max)
    }

    /// The share by which the runs since the latest whole one that needed
    /// more than they reached passed the median of the whole runs before
    /// them, nothing without one: each would have gone further, so the
    /// margin covers at least that much until a whole run says what the
    /// key needs.
    pub(super) fn stopped_share(&self) -> f64 {
        let whole = (self.0.iter()).rposition(|run| matches!(run, Observation::Exact(_)));
        let since = whole.map_or(0, |index| index + 1);
        (since..self.0.len())
            .filter_map(|index| {
                let predicted = median_of_latest(&self.0[..index])?;
                let Observation::AtLeast(peak) = self.0[index] else {
                    return None;
                };
                (predicted > 0.0).then(|| peak as f64 / predicted - 1.0)
            })
            .fold(0.0, f64::max)
    }

    /// How far each run missed the median of the whole runs before it, as
    /// a share of that median. A run that needed more than it reached
    /// counts only where it reached past the prediction, since it says
    /// nothing of how far below it the run would have ended. Runs without
    /// a prediction above nothing count none.
    pub(super) fn errors(&self) -> Vec<f64> {
        let mut errors = Vec::new();
        for (index, run) in self.0.iter().enumerate() {
            let Some(predicted) = median_of_latest(&self.0[..index]) else {
                continue;
            };
            if predicted <= 0.0 {
                continue;
            }
            let error = match *run {
                Observation::Exact(peak) => peak as f64 / predicted - 1.0,
                Observation::AtLeast(peak) if peak as f64 > predicted => {
                    peak as f64 / predicted - 1.0
                }
                Observation::AtLeast(_) => continue,
            };
            errors.push(error);
        }
        errors
    }
}

/// The median of the latest [`CENTRAL_RUNS`] whole runs of `runs`, none
/// without one.
fn median_of_latest(runs: &[Observation]) -> Option<f64> {
    let peaks: Vec<f64> = (runs.iter().rev())
        .filter_map(|run| run.exact())
        .take(CENTRAL_RUNS)
        .collect();
    (!peaks.is_empty()).then(|| quantile(peaks, 0.5))
}

/// Prediction errors, with whose runs they are.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Errors {
    pub(super) errors: Vec<f64>,
    pub(super) source: EstimateSource,
}

/// What a run of a key measures, which its estimate predicts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Measure {
    /// The most memory it held, in bytes.
    Memory,
    /// How long it ran, in seconds, less its pauses.
    Duration,
}

/// What a run measured and how it ended, which each measure reads.
#[derive(Debug, Clone, Copy)]
pub(super) struct Ran {
    pub(super) peak: u64,
    /// The bytes admission counted it at, none where it counted none.
    pub(super) estimate: Option<u64>,
    /// The seconds it ran less its pauses, none where it recorded none.
    pub(super) active: Option<u64>,
    pub(super) whole: bool,
    pub(super) oom_killed: bool,
    pub(super) stop: Option<RunStop>,
}

impl Measure {
    /// What `ran` tells of this measure, none where it tells nothing.
    pub(super) fn observe(self, ran: Ran) -> Option<Observation> {
        match self {
            Self::Memory => Observation::of(&ran),
            Self::Duration => Observation::of_duration(ran.active?, ran.whole, ran.oom_killed),
        }
    }
}

/// One measure of an estimate: its central prediction from `source`'s runs
/// and the margin its prediction errors set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Part {
    pub(super) central: f64,
    pub(super) source: EstimateSource,
    pub(super) margin: f64,
    pub(super) errors: EstimateSource,
}

/// The part of a run predicted at `central` from `source`'s runs, with the
/// margin `errors` set, at least `stopped`'s share of it; none without
/// errors, which leave it unknown.
pub(super) fn part(
    central: f64,
    source: EstimateSource,
    errors: &Errors,
    stopped: f64,
) -> Option<Part> {
    let share = margin_share(&errors.errors)?.max(stopped);
    Some(Part {
        central,
        source,
        margin: central * share,
        errors: errors.source,
    })
}

/// The estimate whose memory `memory` predicts and whose duration
/// `duration` does, none while that is unknown.
pub(super) fn estimate(memory: Part, duration: Option<Part>) -> Estimate {
    let margin = memory.margin as u64;
    Estimate {
        memory: memory.central as u64 + margin,
        source: memory.source,
        margin: Some(Margin {
            memory: margin,
            errors: memory.errors,
        }),
        duration: duration.map(|duration| {
            let margin = duration.margin.ceil() as u64;
            ExpectedDuration {
                seconds: duration.central.ceil() as u64 + margin,
                margin,
                source: duration.source,
                errors: duration.errors,
            }
        }),
    }
}

/// The share of the central prediction its margin adds: the error that
/// [`COVERED`] of `errors` reach no higher than, none below nothing. None
/// without errors, when the estimate is unknown.
fn margin_share(errors: &[f64]) -> Option<f64> {
    (!errors.is_empty()).then(|| quantile(errors.to_vec(), COVERED).max(0.0))
}

/// The value that the `share` of `values`, at least one, reach no higher
/// than, interpolated between the two nearest.
pub(super) fn quantile(mut values: Vec<f64>, share: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    let rank = share * (values.len() - 1) as f64;
    let below = rank.floor() as usize;
    let above = (below + 1).min(values.len() - 1);
    values[below] + (values[above] - values[below]) * (rank - below as f64)
}

#[cfg(test)]
mod tests;
