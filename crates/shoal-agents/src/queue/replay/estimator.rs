use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use shoal_curves::{Curve, Forecast};
use shoal_daemon_base::run_usage::{RunHistory, RunStop, RunUsage};
use shoal_ids::{
    execution_ids::ExecutionId, queue_entry_ids::QueueEntryId, repository_ids::RepositoryId,
};
use shoal_protocol::{
    runs::{Estimate, EstimateSource, ExpectedDuration},
    time::UnixTime,
};

use crate::capacity::JobCost;

use super::{Arrival, Estimates, RunOf};
use crate::queue::foretold::Foretold;

pub(super) struct Estimator {
    estimates: Estimates,
    history: HashMap<RepositoryId, RunHistory>,
    ran: HashSet<QueueEntryId>,
    recorded: Vec<RunOf>,
}

/// A stopped arrival runs again from its start as the same request.
fn request(arrival: &Arrival) -> ExecutionId {
    ExecutionId::from(arrival.id.to_string())
}

fn recorded(arrival: &Arrival) -> Option<Estimate> {
    JobCost::counted_at(arrival.estimate?).estimate
}

fn recorded_length(arrival: &Arrival) -> Option<ExpectedDuration> {
    arrival.runs_for.map(|runs_for| ExpectedDuration {
        seconds: runs_for.as_secs(),
        margin: 0,
        source: EstimateSource::Own,
        errors: EstimateSource::Own,
    })
}

pub(super) enum Ended {
    Whole {
        curve: Curve,
        shortfall: Option<u64>,
    },
    Protection {
        held: u64,
        shortfall: Option<u64>,
    },
    OomKilled {
        held: u64,
    },
}

impl Estimator {
    pub(super) fn new(estimates: Estimates, history: HashMap<RepositoryId, RunHistory>) -> Self {
        Self {
            estimates,
            history,
            ran: HashSet::new(),
            recorded: Vec::new(),
        }
    }

    /// Work without runs of a key keeps what the queue recorded, which keeps no
    /// margin. A wait records no duration, so recorded estimates take the
    /// duration calibration predicts, and work that calibration does not time
    /// takes the length of its recorded run.
    pub(super) fn estimate(&self, arrival: &Arrival) -> Option<Estimate> {
        let estimate = match (self.estimates, &arrival.run) {
            (Estimates::Calibrated, Some(_)) => self.calibrated(arrival)?,
            (Estimates::Calibrated, None) => recorded(arrival)?,
            (Estimates::Recorded, _) => Estimate {
                duration: self
                    .calibrated(arrival)
                    .and_then(|estimate| estimate.duration),
                ..recorded(arrival)?
            },
        };
        Some(Estimate {
            duration: estimate.duration.or_else(|| recorded_length(arrival)),
            ..estimate
        })
    }

    fn calibrated(&self, arrival: &Arrival) -> Option<Estimate> {
        let run = arrival.run.as_ref()?;
        let request = request(arrival);
        let rerun_of = self.ran.contains(&arrival.id).then_some(&request);
        self.history
            .get(&run.repository)?
            .expected(&run.key, rerun_of)
    }

    pub(super) fn forecast(&self, arrival: &Arrival) -> Option<Forecast> {
        let run = arrival.run.as_ref()?;
        Some(self.history.get(&run.repository)?.forecast(run.asked()))
    }

    pub(super) fn foretold(&self, run: &RunOf) -> Option<Foretold> {
        let forecast = self.history.get(&run.repository)?.forecast(run.asked());
        Foretold::before_start(&forecast.outlook())
    }

    pub(super) fn runs_of(&self, repository: &RepositoryId) -> Option<&RunHistory> {
        self.history.get(repository)
    }

    pub(super) fn repositories(&self) -> impl Iterator<Item = &RepositoryId> {
        self.history.keys()
    }

    pub(super) fn ended(
        &mut self,
        arrival: &Arrival,
        estimate: Option<u64>,
        (at, ran): (UnixTime, Duration),
        ended: Ended,
    ) {
        let Some(run) = &arrival.run else {
            return;
        };
        let usage = RunUsage {
            ended_at: at,
            peak_memory: match ended {
                Ended::Whole { .. } => arrival.peak,
                Ended::Protection { held, .. } | Ended::OomKilled { held } => held,
            },
            duration: ran,
            whole: matches!(ended, Ended::Whole { .. }),
            oom_killed: matches!(ended, Ended::OomKilled { .. }),
            estimate,
            pauses: Vec::new(),
            stop: match ended {
                Ended::Whole { .. } | Ended::OomKilled { .. } => None,
                Ended::Protection { .. } => Some(RunStop::Protection),
            },
            curve: match &ended {
                Ended::Whole { curve, .. } => curve.clone(),
                Ended::Protection { .. } | Ended::OomKilled { .. } => Curve::default(),
            },
            after_stop: false,
            failed: false,
            shortfall: match ended {
                Ended::Whole { shortfall, .. } | Ended::Protection { shortfall, .. } => shortfall,
                Ended::OomKilled { .. } => None,
            },
            request: Some(request(arrival)),
            lesson: None,
            arguments: run.arguments,
        };
        self.ran.insert(arrival.id.clone());
        let history = self.history.entry(run.repository.clone()).or_default();
        let lesson = history.lesson(&run.key, &usage);
        history.record(&run.key, &RunUsage { lesson, ..usage });
        self.recorded.push(run.clone());
    }

    /// The runs recorded since the last call.
    pub(super) fn take_recorded(&mut self) -> Vec<RunOf> {
        std::mem::take(&mut self.recorded)
    }
}
