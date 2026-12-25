use std::collections::BTreeMap;

use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::runs::{Estimate, EstimateSource, ExpectedDuration, Margin};

/// How many of a key's latest whole runs its central prediction reads.
pub(super) const CENTRAL_RUNS: usize = 20;

/// How many of a key's latest whole runs, and of those that tell it needs
/// more, are kept for its prediction errors, each predicted from the runs
/// before it.
pub(super) const OBSERVED_RUNS: usize = 40;

/// The share of a key's prediction errors its margin covers: about one run
/// in ten overruns its estimate.
pub const COVERED: f64 = 0.9;

/// What a run tells its key's estimate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Observation {
    /// A whole run, which needed what it reached.
    Exact(u64),
    /// A run cut short or hit by the OOM killer past the estimate it was
    /// admitted at, which needed more than it reached.
    AtLeast(u64),
}

impl Observation {
    /// What the memory of `ran` tells. A run cut short or hit by the OOM
    /// killer, whatever stopped it, tells that it needed more only where
    /// its peak passed the estimate it was admitted at, or where it had
    /// none: Shoal stops by rank, not by who overran, so a run within its
    /// estimate tells nothing.
    fn of(ran: &Ran) -> Option<Self> {
        if ran.whole && !ran.oom_killed {
            return Some(Self::Exact(ran.peak));
        }
        let overran = ran.estimate.is_none_or(|estimate| ran.peak > estimate);
        overran.then_some(Self::AtLeast(ran.peak))
    }

    /// What a run that took `seconds` of its own time tells of how long
    /// its key's runs take: only a whole run, which the OOM killer did not
    /// hit, took what its key needs.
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

/// What a run tells, with the request it ran for: none for a run kept
/// before Shoal kept that, which counts alone.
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

/// What a key's runs tell, the earliest first.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct History(pub(super) Vec<Sample>);

impl History {
    /// What the latest [`OBSERVED_RUNS`] of `runs`, the earliest first,
    /// tell, which its errors read whatever else the table keeps.
    pub(super) fn latest(mut runs: Vec<Sample>) -> Self {
        let older = runs.len().saturating_sub(OBSERVED_RUNS);
        runs.drain(..older);
        Self(runs)
    }

    /// What `observations`, the earliest first, tell, each of its own
    /// request.
    pub(super) fn of(observations: impl IntoIterator<Item = Observation>) -> Self {
        Self(observations.into_iter().map(Sample::from).collect())
    }

    fn observations(&self) -> Vec<Observation> {
        self.0.iter().map(|sample| sample.observation).collect()
    }

    /// What a run is predicted to use before its margin, where it reruns
    /// the request whose first run was `rerun_of`, if any: the median of
    /// the key's latest whole runs, else the highest peak of its runs that
    /// needed more, raised to its [floor](Self::floor). None before any of
    /// these.
    pub(super) fn central(&self, rerun_of: Option<&ExecutionId>) -> Option<f64> {
        let central = median_of_latest(&self.observations()).or_else(|| self.stopped_peak());
        match (central, self.floor(rerun_of)) {
            (Some(central), Some(floor)) => Some(central.max(floor)),
            (central, floor) => central.or(floor),
        }
    }

    /// What a run that reruns the request whose first run was `rerun_of`,
    /// if any, needs at least: the highest peak of the runs since the key's
    /// latest whole run that needed more than they reached, a lower bound
    /// that holds until a whole run says what the key needs. A stop raises
    /// only its own request's reruns, so one request's peak sets no floor
    /// for its whole key; a stop whose request is unknown raises every run.
    pub(super) fn floor(&self, rerun_of: Option<&ExecutionId>) -> Option<f64> {
        (self.stops())
            .filter(|(_, request)| raises(*request, rerun_of))
            .map(|(peak, _)| peak)
            .reduce(f64::max)
    }

    /// The highest peak of the runs since the latest whole one that needed
    /// more than they reached, whichever requests they ran for.
    pub(super) fn stopped_peak(&self) -> Option<f64> {
        self.stops().map(|(peak, _)| peak).reduce(f64::max)
    }

    /// The peaks of the runs since the latest whole one, all of which
    /// needed more than they reached, with the requests they ran for.
    fn stops(&self) -> impl Iterator<Item = (f64, Option<&ExecutionId>)> {
        (self.0.iter().rev()).map_while(|sample| match sample.observation {
            Observation::AtLeast(peak) => Some((peak as f64, sample.request.as_ref())),
            Observation::Exact(_) => None,
        })
    }

    /// How far each request missed the median of the whole runs before its
    /// runs, as `measure` [misses](Measure::miss), each request once. A
    /// run that needed more than it reached counts only where it reached
    /// past the prediction, since it says nothing of how far below it the
    /// run would have ended.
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

/// Of `misses`, each with the request its run ran for, each request's
/// largest in the place of its first, and each miss without a request
/// alone. The runs a request
/// reruns after a stop repeat its work, so their misses tell of it once.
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
    /// The most jobs Shoal let it run at once, none where it gave it no
    /// concurrency.
    pub(super) jobs: Option<u32>,
}

impl Measure {
    /// What `ran` tells of this measure, none where it tells nothing.
    pub(super) fn observe(self, ran: Ran) -> Option<Observation> {
        match self {
            Self::Memory => Observation::of(&ran),
            Self::Duration => Observation::of_duration(ran.active?, ran.whole, ran.oom_killed),
        }
    }

    /// How far a run that `reached` missed its prediction of `predicted`:
    /// memory in bytes, since its misses are alike at any size, and
    /// duration as a share of the prediction, since it scales with the
    /// work. None for a duration predicted at nothing, which no share
    /// measures.
    fn miss(self, reached: f64, predicted: f64) -> Option<f64> {
        match self {
            Self::Memory => Some(reached - predicted),
            Self::Duration => (predicted > 0.0).then(|| reached / predicted - 1.0),
        }
    }

    /// The margin a covered miss of `covered` adds to a prediction of
    /// `central`, as [`Measure::miss`] measures it.
    fn margin(self, central: f64, covered: f64) -> f64 {
        match self {
            Self::Memory => covered,
            Self::Duration => central * covered,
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

/// The `measure` of a run predicted at `central` from `source`'s runs,
/// with the margin `errors` set; none without errors, which leave it
/// unknown.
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

/// The miss a margin covers, never below nothing. None without errors,
/// when the estimate is unknown.
fn covered_miss(errors: &[f64]) -> Option<f64> {
    overrun_bound(errors.to_vec()).map(|bound| bound.max(0.0))
}

/// The error that [`COVERED`] of `errors` reach no higher than, which a
/// prediction adds as its margin; none without errors.
pub fn overrun_bound(errors: Vec<f64>) -> Option<f64> {
    (!errors.is_empty()).then(|| quantile(errors, COVERED))
}

/// Whether a stop of `request` raises a run that reruns the request whose
/// first run was `rerun_of`, if any: a stop of a known request raises only
/// its own reruns.
pub(super) fn raises(request: Option<&ExecutionId>, rerun_of: Option<&ExecutionId>) -> bool {
    request.is_none_or(|request| rerun_of == Some(request))
}

/// The fewest errors whose `share` [`quantile`] no longer reads the
/// largest of them, which fewer must take from more runs than their own:
/// below it, one request that missed by far more than the rest sets the
/// margin alone.
pub(super) fn enough_errors(share: f64) -> usize {
    (2..usize::MAX)
        .find(|&count| rank(share, count) <= (count - 2) as f64)
        .unwrap_or(usize::MAX)
}

/// Where among `count` sorted values the `share` [`quantile`] falls, from
/// the first at 0.
fn rank(share: f64, count: usize) -> f64 {
    share * (count - 1) as f64
}

/// The value that the `share` of `values`, at least one, reach no higher
/// than, interpolated between the two nearest.
pub(super) fn quantile(mut values: Vec<f64>, share: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    let rank = rank(share, values.len());
    let below = rank.floor() as usize;
    let above = (below + 1).min(values.len() - 1);
    values[below] + (values[above] - values[below]) * (rank - below as f64)
}

#[cfg(test)]
mod tests;
