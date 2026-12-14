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
    prediction: Option<Prediction>,
}

impl Forecast {
    /// A forecast of a run that has yet to report, against the curves of
    /// its key's `earlier` runs; none where they are too few to predict
    /// from.
    pub fn new<'a>(earlier: impl IntoIterator<Item = &'a Curve>) -> Option<Self> {
        Some(Self {
            recording: Recording::new(READ_STEP),
            matcher: Matcher::new(earlier)?,
            prediction: None,
        })
    }

    pub fn record(&mut self, reading: Reading) {
        self.recording.record(reading);
        self.matcher.follow(&self.recording.curve());
        self.prediction = self.matcher.prediction();
    }

    /// Count nothing over the time until `at` after the run started, as
    /// while it was paused.
    pub fn skip(&mut self, at: Duration) {
        self.recording.skip(at);
    }

    pub fn prediction(&self) -> Option<Prediction> {
        self.prediction
    }
}
