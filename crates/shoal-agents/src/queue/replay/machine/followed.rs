use std::time::Duration;

use shoal_curves::{Curve, Forecast, Prediction, Profile, READ_STEP, Reading, Recording};

/// What the replay read of a run since it started from its beginning, as
/// the daemon reads a run, and its forecast against its key's earlier runs.
#[derive(Debug, Clone)]
pub(super) struct Followed {
    readings: Recording,
    /// None where its key has too few runs with curves.
    forecast: Option<Forecast>,
}

/// How a followed run ended: the curve its readings made, which its key's
/// runs keep, and how far it used more than its forecast predicted.
pub(super) struct Run {
    pub(super) curve: Curve,
    pub(super) shortfall: Option<u64>,
}

impl Followed {
    pub(super) fn new(forecast: Option<Forecast>) -> Self {
        Self {
            readings: Recording::new(READ_STEP),
            forecast,
        }
    }

    pub(super) fn prediction(&self) -> Option<Prediction> {
        self.forecast.as_ref()?.prediction()
    }

    /// What it is predicted to hold in each step from now, with `margin`
    /// for how far its key's predictions miss, none while it predicts
    /// nothing.
    pub(super) fn rest(&self, margin: u64) -> Option<Profile> {
        self.forecast.as_ref()?.memory_rest(1, margin)
    }

    pub(super) fn record(&mut self, reading: Reading) {
        if let Some(forecast) = &mut self.forecast {
            forecast.record(reading.clone());
        }
        self.readings.record(reading);
    }

    /// How far it has used more than its forecast predicted so far, as
    /// protection stops it.
    pub(super) fn shortfall(&self) -> Option<u64> {
        self.forecast.as_ref()?.shortfall()
    }

    /// The run that ended after running for `ran`.
    pub(super) fn end(self, ran: Duration) -> Run {
        let curve = self.readings.curve();
        let shortfall = self.forecast.and_then(|mut forecast| {
            forecast.end(&curve, ran);
            forecast.shortfall()
        });
        Run { curve, shortfall }
    }
}

#[cfg(test)]
mod tests;
