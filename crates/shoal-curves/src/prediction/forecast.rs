//! A running run's curve as the daemon gathers it from the run's reports,
//! matched against its key's earlier runs as each reading arrives.
use std::time::Duration;

use super::{Matcher, Prediction};
use crate::{
    curve::Curve,
    recording::{READ_STEP, Reading, Recording},
};

#[derive(Debug, Clone)]
pub struct Forecast {
    recording: Recording,
    matcher: Matcher,
}

impl Forecast {
    /// A forecast of a run that has yet to report, against the curves of
    /// its key's `earlier` runs and the `shortfalls` of its latest predicted
    /// runs; none where they are too few to predict from.
    pub fn new<'a>(
        earlier: impl IntoIterator<Item = &'a Curve>,
        shortfalls: impl IntoIterator<Item = u64>,
    ) -> Option<Self> {
        Some(Self {
            recording: Recording::new(READ_STEP),
            matcher: Matcher::new(earlier, shortfalls)?,
        })
    }

    pub fn record(&mut self, reading: Reading) {
        self.recording.record(reading);
        self.matcher.follow(&self.recording.curve());
    }

    /// Count nothing over the time until `at` after the run started, as
    /// while it was paused.
    pub fn skip(&mut self, at: Duration) {
        self.recording.skip(at);
    }

    pub fn prediction(&self) -> Option<Prediction> {
        self.matcher.prediction()
    }

    /// Compare the run's final `curve`, whose last samples may postdate
    /// its last reading, where the run ended `ended` after its readings
    /// began. The curve began no later than its steps but the last before
    /// that end, so its steps fall no earlier than they did.
    pub fn end(&mut self, curve: &Curve, ended: Duration) {
        let sampled =
            curve.step() * u32::try_from(curve.steps().len().saturating_sub(1)).unwrap_or(u32::MAX);
        self.matcher.end(curve, ended.saturating_sub(sampled));
    }

    /// How far the run used more than it was predicted to need, as
    /// [`Matcher::shortfall`] says.
    pub fn shortfall(&self) -> Option<u64> {
        self.matcher.shortfall()
    }
}
