//! A running run's curve as the daemon gathers it from the run's reports,
//! matched against its key's earlier runs as each reading arrives.
use std::time::Duration;

use super::{Matcher, Prediction, Rest, waiting_profile};
use crate::{
    curve::Curve,
    outlook::{Follower, Outlook},
    profile::Profile,
    recording::{READ_STEP, Reading, Recording},
};

#[derive(Debug, Clone)]
pub struct Forecast {
    recording: Recording,
    /// None where its key has too few earlier runs to predict from.
    matcher: Option<Matcher>,
    outlook: Follower,
    /// What the run is expected to hold in each step from its start before
    /// it starts.
    waiting: Option<Profile>,
    /// How long the run had run when the forecast began following it, from
    /// which the times it is given count.
    joined: Duration,
}

impl Forecast {
    /// A forecast of a run that has yet to report, against the curves of
    /// its key's `earlier` runs, whose predictions miss by `missed_by`, and
    /// with `outlook` following it.
    pub fn new<'a>(
        earlier: impl IntoIterator<Item = &'a Curve>,
        missed_by: Option<u64>,
        outlook: Follower,
    ) -> Self {
        let earlier: Vec<&Curve> = earlier.into_iter().collect();
        Self {
            recording: Recording::new(READ_STEP),
            matcher: Matcher::new(earlier.iter().copied(), missed_by),
            outlook,
            waiting: waiting_profile(earlier),
            joined: Duration::ZERO,
        }
    }

    /// Follow a run that recorded `so_far` before the forecast began, as
    /// for a daemon that missed its start. The times it is given from now
    /// count from that recording's latest reading.
    pub fn joined(mut self, so_far: Recording) -> Self {
        self.joined = so_far.latest().unwrap_or_default();
        self.follow(so_far);
        self
    }

    /// Add `reading`, made `reading.at` after the forecast began following.
    pub fn record(&mut self, reading: Reading) {
        let at = self.joined + reading.at;
        self.recording.record(Reading { at, ..reading });
        self.match_recording();
    }

    /// Follow the run by its whole recording `so_far`, as kept elsewhere.
    pub fn follow(&mut self, so_far: Recording) {
        self.recording = so_far;
        self.match_recording();
    }

    fn match_recording(&mut self) {
        let curve = self.recording.curve();
        if let Some(matcher) = &mut self.matcher {
            matcher.follow(&curve);
        }
        self.outlook.follow(&curve, self.recording.paused());
    }

    /// Count nothing over the time until `at` after the forecast began
    /// following, as while the run was paused.
    pub fn skip(&mut self, at: Duration) {
        self.recording.skip(self.joined + at);
    }

    pub fn prediction(&self) -> Option<Prediction> {
        self.matcher.as_ref()?.prediction()
    }

    /// What the run is expected to do from now on, or before it starts,
    /// from its start.
    pub fn outlook(&self) -> Outlook {
        self.outlook.outlook()
    }

    /// Compare the run's final `curve`, whose last samples may postdate
    /// its last reading, where the run ended `ended` after the forecast
    /// began following. The curve began no later than its steps but the
    /// last before that end, so its steps fall no earlier than they did.
    pub fn end(&mut self, curve: &Curve, ended: Duration) {
        let ended = self.joined + ended;
        let sampled =
            curve.step() * u32::try_from(curve.steps().len().saturating_sub(1)).unwrap_or(u32::MAX);
        if let Some(matcher) = &mut self.matcher {
            matcher.end(curve, ended.saturating_sub(sampled));
        }
    }

    /// Compare the run's final `curve`, which starts where the recording
    /// the forecast followed does.
    pub fn end_from_start(&mut self, curve: &Curve) {
        if let Some(matcher) = &mut self.matcher {
            matcher.end(curve, Duration::ZERO);
        }
    }

    /// How far the run used more than it was predicted to need, as
    /// [`Matcher::shortfall`] says.
    pub fn shortfall(&self) -> Option<u64> {
        self.matcher.as_ref()?.shortfall()
    }

    /// What one unit of the run's concurrency is predicted to cost in each
    /// step from now, none where it predicts nothing.
    pub fn rest(&self) -> Option<Rest> {
        self.matcher.as_ref()?.rest()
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
