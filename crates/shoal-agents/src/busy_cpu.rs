use std::{collections::VecDeque, sync::Mutex, time::Duration};

use tokio::time::Instant;

use crate::process::load::CpuTicks;

#[derive(Default)]
pub struct BusyCpu {
    samples: Mutex<VecDeque<(Instant, CpuTicks)>>,
}

impl BusyCpu {
    /// Forgets every sample on a failed reading or a gap over `gap`, since a
    /// window must be continuous.
    pub fn observe(&self, now: Instant, ticks: Option<CpuTicks>, gap: Duration, window: Duration) {
        let mut samples = self.samples.lock().unwrap();
        let Some(ticks) = ticks else {
            samples.clear();
            return;
        };
        if samples
            .back()
            .is_some_and(|(previous, _)| now.duration_since(*previous) > gap)
        {
            samples.clear();
        }
        samples.push_back((now, ticks));
        while samples
            .get(1)
            .is_some_and(|(time, _)| now.duration_since(*time) >= window)
        {
            samples.pop_front();
        }
    }

    /// Counts niced time, since CI jobs run niced and only then show as
    /// competing for the cores. `None` until the samples span the window, or
    /// once the newest is more than `gap` old, as while sampling pauses.
    pub fn percent(&self, now: Instant, window: Duration, gap: Duration) -> Option<f64> {
        let samples = self.samples.lock().unwrap();
        let (newest, ticks) = samples.back()?;
        if now.duration_since(*newest) > gap {
            return None;
        }
        let (_, earlier) = samples
            .iter()
            .rev()
            .find(|(time, _)| newest.duration_since(*time) >= window)?;
        ticks.busy_percent_since(*earlier)
    }
}

#[cfg(test)]
mod tests;
