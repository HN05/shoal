//! The runners of `shoal run` commands: a test records each start, and the
//! runner runs as this process until the test ends.
use std::sync::atomic::Ordering;

use anyhow::{Context as _, Result, ensure};

use super::Recorded;
use crate::daemon::Runners;
use crate::handed_runs::{Runner, RunnerStart};

impl Runners for Recorded {
    fn start_runner(&self, start: RunnerStart<'_>) -> Result<Runner> {
        ensure!(
            !self.fail_runners.load(Ordering::SeqCst),
            "the runner did not start"
        );
        let mut starts = self.runner_starts.lock().unwrap();
        starts.push((start.run.clone(), start.arrived_at));
        let process = shoal_core::process::identity::capture(std::process::id())?
            .context("this process cannot be identified")?;
        Ok(Runner {
            process,
            exit: Box::pin(std::future::pending()),
        })
    }
}
