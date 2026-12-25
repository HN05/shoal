use std::time::Duration;

use shoal_curves::{Curve, Forecast, Prediction, Profile, READ_STEP, Reading, Recording};

#[derive(Debug, Clone)]
pub(super) struct Followed {
    readings: Recording,
    forecast: Option<Forecast>,
}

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

    pub(super) fn rest(&self, margin: u64) -> Option<Profile> {
        self.forecast.as_ref()?.memory_rest(1, margin)
    }

    pub(super) fn record(&mut self, reading: Reading) {
        if let Some(forecast) = &mut self.forecast {
            forecast.record(reading.clone());
        }
        self.readings.record(reading);
    }

    pub(super) fn shortfall(&self) -> Option<u64> {
        self.forecast.as_ref()?.shortfall()
    }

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
