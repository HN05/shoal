use std::{collections::HashMap, time::Duration};

use shoal_daemon_base::run_usage::{RunHistory, RunStop, RunUsage};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{runs::Estimate, time::UnixTime};

use crate::capacity::JobCost;

use super::{Arrival, Estimates};

/// The estimates a replay counts work at, and the runs that set them.
pub(super) struct Estimator {
    estimates: Estimates,
    history: HashMap<RepositoryId, RunHistory>,
}

/// How a replayed run ended, as its key's estimate reads it.
pub(super) enum Ended {
    Whole,
    /// Protection stopped it once it had `held` at most.
    Protection {
        held: u64,
    },
}

impl Estimator {
    pub(super) fn new(estimates: Estimates, history: HashMap<RepositoryId, RunHistory>) -> Self {
        Self { estimates, history }
    }

    /// What admission counts `arrival` at as it joins the queue, none
    /// while its estimate is unknown. Work without runs of a key keeps
    /// what the queue recorded, which keeps no margin.
    pub(super) fn estimate(&self, arrival: &Arrival) -> Option<Estimate> {
        match (self.estimates, &arrival.run) {
            (Estimates::Calibrated, Some(run)) => {
                let history = self.history.get(&run.repository)?;
                history.expected(&run.key)
            }
            (Estimates::Recorded, _) | (Estimates::Calibrated, None) => {
                Some(JobCost::counted_at(arrival.estimate?).estimate?)
            }
        }
    }

    /// Keep the run of `arrival`, admitted at `estimate`, that ended at
    /// `at` after `ran`, as the daemon keeps it.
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
                Ended::Whole => arrival.peak,
                Ended::Protection { held } => held,
            },
            duration: ran,
            whole: matches!(ended, Ended::Whole),
            oom_killed: false,
            estimate,
            pauses: Vec::new(),
            stop: match ended {
                Ended::Whole => None,
                Ended::Protection { .. } => Some(RunStop::Protection),
            },
            curve: Default::default(),
            after_stop: false,
            failed: false,
            shortfall: None,
        };
        (self.history.entry(run.repository.clone()))
            .or_default()
            .record(&run.key, &usage);
    }
}
