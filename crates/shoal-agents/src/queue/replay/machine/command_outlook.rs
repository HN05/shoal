//! What was expected of a configured command as it started, which the
//! report checks once it ended.
use shoal_curves::{Curve, Expected, Forecast, Outlook, PROFILE_STEP};
use shoal_daemon_base::run_usage::RunKey;
use shoal_protocol::runs::CommandKey;

use crate::queue::replay::Arrival;

#[derive(Debug, Clone)]
pub(super) struct CommandOutlook {
    pub(super) arguments: Option<bool>,
    expected: Expected,
}

impl CommandOutlook {
    /// What `forecast` expects of `arrival` as it starts; none for other
    /// work than a configured command and where the run is unfamiliar.
    pub(super) fn of(arrival: &Arrival, forecast: &Forecast) -> Option<Self> {
        let run = arrival.run.as_ref()?;
        let RunKey::Command(CommandKey::Named(_)) = run.key else {
            return None;
        };
        let Outlook::Expected(expected) = forecast.outlook() else {
            return None;
        };
        Some(Self {
            arguments: run.arguments,
            expected,
        })
    }

    /// Whether a run that held `curve` passed the high memory expected of
    /// it in some step; none where nothing read its memory.
    pub(super) fn passed(&self, curve: &Curve) -> Option<bool> {
        let jobs = curve.most_jobs().unwrap_or(1);
        let high = self.expected.demand(jobs).memory.high;
        let passed = |(at, step): (usize, &Option<shoal_curves::Step>)| {
            let after = curve.step().as_secs_f64() * at as f64;
            let foreseen = high.at((after / PROFILE_STEP.as_secs_f64()) as usize);
            step.as_ref().map(|step| step.memory > foreseen)
        };
        (curve.steps().iter().enumerate())
            .filter_map(passed)
            .reduce(|any, passed| any || passed)
    }
}
