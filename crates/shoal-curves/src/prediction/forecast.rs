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
    /// How long the run had run when the forecast began following it, from
    /// which the times it is given count.
    joined: Duration,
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
            joined: Duration::ZERO,
        })
    }

    /// Follow a run that recorded `so_far` before the forecast began, as
    /// for a daemon that missed its start. The times it is given from now
    /// count from that recording's latest reading.
    pub fn joined(mut self, so_far: Recording) -> Self {
        self.joined = so_far.latest().unwrap_or_default();
        self.recording = so_far;
        self.matcher.follow(&self.recording.curve());
        self
    }

    /// Add `reading`, made `reading.at` after the forecast began following.
    pub fn record(&mut self, reading: Reading) {
        let at = self.joined + reading.at;
        self.recording.record(Reading { at, ..reading });
        self.matcher.follow(&self.recording.curve());
    }

    /// Count nothing over the time until `at` after the forecast began
    /// following, as while the run was paused.
    pub fn skip(&mut self, at: Duration) {
        self.recording.skip(self.joined + at);
    }

    pub fn prediction(&self) -> Option<Prediction> {
        self.matcher.prediction()
    }

    /// Compare the run's final `curve`, whose last samples may postdate
    /// its last reading, where the run ended `ended` after the forecast
    /// began following. The curve began no later than its steps but the
    /// last before that end, so its steps fall no earlier than they did.
    pub fn end(&mut self, curve: &Curve, ended: Duration) {
        let ended = self.joined + ended;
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
