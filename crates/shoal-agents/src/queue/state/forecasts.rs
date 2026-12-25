use shoal_curves::{Cpu, Curve, FifoUse, Forecast, Prediction, Profile, Programs, Reading};
use shoal_daemon_base::run_usage::Interruptions;
use shoal_protocol::{byte_counts::ByteCount, runs::Predicted};

use super::{OneShot, OneShotAdmission};

impl OneShot {
    pub(super) fn prediction(&self) -> Option<Prediction> {
        self.admitted.borrow().as_ref()?;
        self.forecast.as_ref()?.prediction()
    }

    /// At the jobs it runs, its margin included.
    pub(super) fn rest(&self) -> Option<Profile> {
        self.admitted.borrow().as_ref()?;
        let jobs = self.controlled().map_or(1, |held| held.jobs());
        self.forecast.as_ref()?.memory_rest(jobs, self.margin())
    }

    pub(super) fn waiting_profile(&self) -> Option<Profile> {
        if !self.waits() {
            return None;
        }
        self.forecast.as_ref()?.waiting_profile().cloned()
    }

    fn keep_least_predicted(&mut self) {
        let (Some(prediction), Some(counted)) = (self.prediction(), self.expected()) else {
            return;
        };
        if self
            .least_predicted
            .is_some_and(|least| least.least.0 <= counted)
        {
            return;
        }
        self.least_predicted = Some(Predicted {
            least: ByteCount(counted),
            from: u32::try_from(prediction.neighbours).unwrap_or(u32::MAX),
        });
    }
}

impl OneShotAdmission<'_> {
    pub fn forecasts_with(&self, forecast: Forecast) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        if let Some(run) = oneshots.runs.get_mut(&self.number) {
            run.forecast = Some(forecast);
        }
    }

    pub fn interrupts_at(&self, interruptions: Interruptions) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        if let Some(run) = oneshots.runs.get_mut(&self.number) {
            run.interruptions = interruptions;
        }
    }

    pub fn never_pauses(&self) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        if let Some(run) = oneshots.runs.get_mut(&self.number) {
            run.configured_to_pause = false;
        }
    }

    /// Takes the most `memory` and `jobs` a read found since the previous
    /// report, as a recorded curve's step does. A paused run's curve counts
    /// nothing over its pause.
    pub fn reads(&self, memory: u64, cpu: Option<Cpu>, jobs: Option<u32>) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        let Some(run) = oneshots.runs.get_mut(&self.number) else {
            return;
        };
        let Some(at) = run.admitted.borrow().map(|admitted| admitted.elapsed()) else {
            return;
        };
        let paused = run.pause_state.paused();
        let Some(forecast) = run.forecast.as_mut() else {
            return;
        };
        if paused {
            return forecast.skip(at);
        }
        forecast.record(Reading {
            at,
            memory,
            cpu,
            concurrency: jobs,
            programs: Programs::new(),
            fifo: FifoUse::Unknown,
        });
        run.keep_least_predicted();
    }

    /// Must run before admission keeps how far the run used more than
    /// predicted. Its readings count from admission, which came before the run
    /// began.
    pub fn ended_with(&self, curve: &Curve) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        let Some(run) = oneshots.runs.get_mut(&self.number) else {
            return;
        };
        let Some(admitted) = run.admitted.borrow().map(|admitted| admitted.elapsed()) else {
            return;
        };
        if let Some(forecast) = run.forecast.as_mut() {
            forecast.end(curve, admitted);
        }
    }

    pub fn paused(&self) -> bool {
        let oneshots = self.queue.oneshots.lock().unwrap();
        (oneshots.runs.get(&self.number)).is_some_and(|run| run.pause_state.paused())
    }
}

#[cfg(test)]
mod tests;
