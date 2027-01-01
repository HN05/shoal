use std::time::Duration;

use serde::Deserialize;
use shoal_curves::Curve;
use shoal_ids::execution_ids::ExecutionId;

use super::{RunStop, RunUsage};
use crate::time::UnixTime;

#[derive(Deserialize)]
pub struct Fixture {
    pub runs: Vec<FixtureRun>,
}

impl Fixture {
    pub fn test_runs() -> Self {
        let fixture = include_str!("../../tests/fixtures/test_curves.json");
        serde_json::from_str(fixture).expect("a fixture of run_curves.py")
    }

    /// One request ran a test that grew without bound, to 186 GiB on a machine
    /// of 16 GiB, across five runs its wrapper reran after each stop.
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
    #[serde(rename = "duration")]
    pub duration_seconds: u64,
    pub curve: Curve,
    #[serde(default)]
    pub estimate: Option<u64>,
    #[serde(default, rename = "pauses")]
    pub pause_seconds: Vec<u64>,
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
            duration: Duration::from_secs(self.duration_seconds),
            whole: self.whole,
            oom_killed: self.oom_killed,
            estimate: self.estimate,
            pauses: (self.pause_seconds.iter().copied().map(Duration::from_secs)).collect(),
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
