use std::collections::BTreeMap;

use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::runs::{Estimate, EstimateSource, ExpectedDuration, Margin};

pub(super) const CENTRAL_RUNS: usize = 20;

pub(super) const OBSERVED_RUNS: usize = 40;

pub const COVERED: f64 = 0.9;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Observation {
    Exact(u64),
    AtLeast(u64),
}

impl Observation {
    /// Shoal stops by rank, not by who overran, so a run cut short within its
    /// estimate tells nothing.
    fn of(ran: &Ran) -> Option<Self> {
        if ran.whole && !ran.oom_killed {
            return Some(Self::Exact(ran.peak));
        }
        let overran = ran.estimate.is_none_or(|estimate| ran.peak > estimate);
        overran.then_some(Self::AtLeast(ran.peak))
    }

    pub(super) fn of_duration(seconds: u64, whole: bool, oom_killed: bool) -> Option<Self> {
        (whole && !oom_killed).then_some(Self::Exact(seconds))
    }

    pub(super) fn exact(self) -> Option<f64> {
        match self {
            Self::Exact(peak) => Some(peak as f64),
            Self::AtLeast(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Sample {
    pub(super) observation: Observation,
    pub(super) request: Option<ExecutionId>,
}

impl From<Observation> for Sample {
    fn from(observation: Observation) -> Self {
        Self {
            observation,
            request: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct History(pub(super) Vec<Sample>);

impl History {
    pub(super) fn latest(mut runs: Vec<Sample>) -> Self {
        let older = runs.len().saturating_sub(OBSERVED_RUNS);
        runs.drain(..older);
        Self(runs)
    }

    pub(super) fn of(observations: impl IntoIterator<Item = Observation>) -> Self {
        Self(observations.into_iter().map(Sample::from).collect())
    }

    fn observations(&self) -> Vec<Observation> {
        self.0.iter().map(|sample| sample.observation).collect()
    }

    pub(super) fn central(&self, rerun_of: Option<&ExecutionId>) -> Option<f64> {
        let central = median_of_latest(&self.observations()).or_else(|| self.stopped_peak());
        match (central, self.floor(rerun_of)) {
            (Some(central), Some(floor)) => Some(central.max(floor)),
            (central, floor) => central.or(floor),
        }
    }

    pub(super) fn floor(&self, rerun_of: Option<&ExecutionId>) -> Option<f64> {
        (self.stops())
            .filter(|(_, request)| raises(*request, rerun_of))
            .map(|(peak, _)| peak)
            .reduce(f64::max)
    }

    pub(super) fn stopped_peak(&self) -> Option<f64> {
        self.stops().map(|(peak, _)| peak).reduce(f64::max)
    }

    fn stops(&self) -> impl Iterator<Item = (f64, Option<&ExecutionId>)> {
        (self.0.iter().rev()).map_while(|sample| match sample.observation {
            Observation::AtLeast(peak) => Some((peak as f64, sample.request.as_ref())),
            Observation::Exact(_) => None,
        })
    }

    /// A run that needed more than it reached counts only where it reached past
    /// the prediction, since it says nothing of how far below it the run would
    /// have ended.
    pub(super) fn errors(&self, measure: Measure) -> Vec<f64> {
        let observations = self.observations();
        let misses = (self.0.iter().enumerate()).filter_map(|(index, sample)| {
            let predicted = median_of_latest(&observations[..index])?;
            let reached = match sample.observation {
                Observation::Exact(reached) => reached as f64,
                Observation::AtLeast(reached) if reached as f64 > predicted => reached as f64,
                Observation::AtLeast(_) => return None,
            };
            Some((sample.request.as_ref(), measure.miss(reached, predicted)?))
        });
        once_per_request(misses)
    }
}

/// The runs a request reruns after a stop repeat its work, so their misses tell
/// of it once.
pub(super) fn once_per_request<'a>(
    misses: impl IntoIterator<Item = (Option<&'a ExecutionId>, f64)>,
) -> Vec<f64> {
    let mut kept = Vec::new();
    let mut places: BTreeMap<&ExecutionId, usize> = BTreeMap::new();
    for (request, miss) in misses {
        match request.map(|request| (request, places.get(request))) {
            Some((_, Some(&place))) => kept[place] = f64::max(kept[place], miss),
            Some((request, None)) => {
                places.insert(request, kept.len());
                kept.push(miss);
            }
            None => kept.push(miss),
        }
    }
    kept
}

fn median_of_latest(runs: &[Observation]) -> Option<f64> {
    let peaks: Vec<f64> = (runs.iter().rev())
        .filter_map(|run| run.exact())
        .take(CENTRAL_RUNS)
        .collect();
    (!peaks.is_empty()).then(|| quantile(peaks, 0.5))
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Errors {
    pub(super) errors: Vec<f64>,
    pub(super) source: EstimateSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Measure {
    Memory,
    Duration,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Ran {
    pub(super) peak: u64,
    pub(super) estimate: Option<u64>,
    pub(super) active: Option<u64>,
    pub(super) whole: bool,
    pub(super) oom_killed: bool,
    pub(super) jobs: Option<u32>,
}

impl Measure {
    pub(super) fn observe(self, ran: Ran) -> Option<Observation> {
        match self {
            Self::Memory => Observation::of(&ran),
            Self::Duration => Observation::of_duration(ran.active?, ran.whole, ran.oom_killed),
        }
    }

    /// Memory misses are alike in bytes at any size, while a duration's scale
    /// with the work.
    fn miss(self, reached: f64, predicted: f64) -> Option<f64> {
        match self {
            Self::Memory => Some(reached - predicted),
            Self::Duration => (predicted > 0.0).then(|| reached / predicted - 1.0),
        }
    }

    fn margin(self, central: f64, covered: f64) -> f64 {
        match self {
            Self::Memory => covered,
            Self::Duration => central * covered,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Part {
    pub(super) central: f64,
    pub(super) source: EstimateSource,
    pub(super) margin: f64,
    pub(super) errors: EstimateSource,
}

pub(super) fn part(
    measure: Measure,
    central: f64,
    source: EstimateSource,
    errors: &Errors,
) -> Option<Part> {
    let covered = covered_miss(&errors.errors)?;
    Some(Part {
        central,
        source,
        margin: measure.margin(central, covered),
        errors: errors.source,
    })
}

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

fn covered_miss(errors: &[f64]) -> Option<f64> {
    overrun_bound(errors.to_vec()).map(|bound| bound.max(0.0))
}

pub fn overrun_bound(errors: Vec<f64>) -> Option<f64> {
    (!errors.is_empty()).then(|| quantile(errors, COVERED))
}

/// A stop raises only its own request's reruns, so one request's peak sets no
/// floor for its whole key.
pub(super) fn raises(request: Option<&ExecutionId>, rerun_of: Option<&ExecutionId>) -> bool {
    request.is_none_or(|request| rerun_of == Some(request))
}

/// With fewer errors, one request that missed by far more than the rest sets
/// the margin alone.
pub(super) fn enough_errors(share: f64) -> usize {
    (2..usize::MAX)
        .find(|&count| rank(share, count) <= (count - 2) as f64)
        .unwrap_or(usize::MAX)
}

fn rank(share: f64, count: usize) -> f64 {
    share * (count - 1) as f64
}

pub(super) fn quantile(mut values: Vec<f64>, share: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    let rank = rank(share, values.len());
    let below = rank.floor() as usize;
    let above = (below + 1).min(values.len() - 1);
    values[below] + (values[above] - values[below]) * (rank - below as f64)
}

#[cfg(test)]
mod tests;
