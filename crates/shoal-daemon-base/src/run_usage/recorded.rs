//! Recorded runs of a key, as `scripts/run_curves.py` writes them, which
//! tests replay.
use std::time::Duration;

use serde::Deserialize;
use shoal_curves::Curve;
use shoal_ids::execution_ids::ExecutionId;

use super::{RunStop, RunUsage};
use crate::time::UnixTime;

/// A key's runs, the earliest first.
#[derive(Deserialize)]
pub struct Fixture {
    pub runs: Vec<FixtureRun>,
}

impl Fixture {
    /// The runs of the repository's `test` command on one machine.
    pub fn test_runs() -> Self {
        let fixture = include_str!("../../tests/fixtures/test_curves.json");
        serde_json::from_str(fixture).expect("a fixture of run_curves.py")
    }

    /// The runs of devmini's `test-affected` from 21 to 25 December 2026.
    /// One request of it ran a test that grew without bound, to 186 GiB on
    /// a machine of 16 GiB, across five runs its wrapper reran after each
    /// stop. Its runs name it as their request, and no other run names one.
    pub fn test_affected_runs() -> Self {
        let fixture = include_str!("../../tests/fixtures/test_affected_runs.json");
        let runs = serde_json::from_str(fixture).expect("a fixture of recorded runs");
        Self { runs }
    }
}

#[derive(Deserialize)]
pub struct FixtureRun {
    pub ended_at: UnixTime,
    pub whole: bool,
    pub oom_killed: bool,
    pub peak_memory: u64,
    /// In seconds.
    pub duration: u64,
    pub curve: Curve,
    #[serde(default)]
    pub estimate: Option<u64>,
    /// In seconds.
    #[serde(default)]
    pub pauses: Vec<u64>,
    #[serde(default)]
    pub stop: Option<RunStop>,
    #[serde(default)]
    pub after_stop: bool,
    #[serde(default)]
    pub failed: bool,
    #[serde(default)]
    pub shortfall: Option<u64>,
    #[serde(default)]
    pub request: Option<ExecutionId>,
}

impl FixtureRun {
    pub fn usage(&self) -> RunUsage {
        RunUsage {
            ended_at: self.ended_at,
            peak_memory: self.peak_memory,
            duration: Duration::from_secs(self.duration),
            whole: self.whole,
            oom_killed: self.oom_killed,
            estimate: self.estimate,
            pauses: (self.pauses.iter().copied().map(Duration::from_secs)).collect(),
            stop: self.stop,
            curve: self.curve.clone(),
            after_stop: self.after_stop,
            failed: self.failed,
            shortfall: self.shortfall,
            request: self.request.clone(),
            lesson: None,
            arguments: None,
        }
    }
}
