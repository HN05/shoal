use shoal_protocol::runs::{Estimate, EstimateSource, ExpectedDuration, Margin};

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
    pub(super) fn floor(&self) -> Option<f64> {
        (self.0.iter().rev())
            .map_while(|run| match run {
                Observation::AtLeast(peak) => Some(*peak as f64),
                Observation::Exact(_) => None,
            })
            .reduce(f64::max)
    }

    /// How far each run missed the median of the whole runs before it, as
    /// `measure` [misses](Measure::miss). A run that needed more than it
    /// reached counts only where it reached past the prediction, since it
    /// says nothing of how far below it the run would have ended.
    pub(super) fn errors(&self, measure: Measure) -> Vec<f64> {
        (self.0.iter().enumerate())
            .filter_map(|(index, run)| {
                let predicted = median_of_latest(&self.0[..index])?;
                let reached = match *run {
                    Observation::Exact(reached) => reached as f64,
                    Observation::AtLeast(reached) if reached as f64 > predicted => reached as f64,
                    Observation::AtLeast(_) => return None,
                };
                measure.miss(reached, predicted)
            })
            .collect()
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
