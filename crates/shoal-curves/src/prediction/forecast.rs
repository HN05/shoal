//! A running run's curve as the daemon gathers it from the run's reports,
//! matched against its key's earlier runs as each reading arrives.
use std::time::Duration;

use super::{Matcher, Prediction, Rest, waiting_profile};
use crate::{
    curve::Curve,
    profile::Profile,
    recording::{READ_STEP, Reading, Recording},
};

#[derive(Debug, Clone)]
pub struct Forecast {
    recording: Recording,
    matcher: Matcher,
    /// What the run is expected to hold in each step from its start before
    /// it starts.
    waiting: Option<Profile>,
}

impl Forecast {
    /// A forecast of a run that has yet to report, against the curves of
    /// its key's `earlier` runs and the `shortfalls` of its latest predicted
    /// runs; none where they are too few to predict from.
    pub fn new<'a>(
        earlier: impl IntoIterator<Item = &'a Curve>,
        shortfalls: impl IntoIterator<Item = u64>,
    ) -> Option<Self> {
        let earlier: Vec<&Curve> = earlier.into_iter().collect();
        Some(Self {
            recording: Recording::new(READ_STEP),
            matcher: Matcher::new(earlier.iter().copied(), shortfalls)?,
            waiting: waiting_profile(earlier),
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

    /// What one unit of the run's concurrency is predicted to cost in each
    /// step from now, none where it predicts nothing.
    pub fn rest(&self) -> Option<Rest> {
        self.matcher.rest()
    }

    /// The bytes the run is predicted to hold in each step from now, running
    /// `units` at once, with `margin` bytes for how far its key's predictions
    /// miss; none while it predicts nothing.
    pub fn memory_rest(&self, units: u32, margin: u64) -> Option<Profile> {
        self.prediction()?;
        Some(self.rest()?.memory(units, margin))
    }

    /// What the run is expected to hold in each step from its start, while
    /// it has yet to start.
    pub fn waiting_profile(&self) -> Option<&Profile> {
        self.waiting.as_ref()
    }
}
