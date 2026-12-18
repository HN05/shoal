//! Recorded runs of a key, as `scripts/run_curves.py` writes them, which
//! tests replay.
use std::time::Duration;

use serde::Deserialize;
use shoal_curves::Curve;

use super::RunUsage;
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

    /// The runs of the repository's seed build on one machine.
    pub fn seed_builds() -> Self {
        let fixture = include_str!("../../tests/fixtures/seed_build_curves.json");
        serde_json::from_str(fixture).expect("a fixture of run_curves.py")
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
}

impl FixtureRun {
    pub fn usage(&self) -> RunUsage {
        RunUsage {
            ended_at: self.ended_at,
            peak_memory: self.peak_memory,
            duration: Duration::from_secs(self.duration),
            whole: self.whole,
            oom_killed: self.oom_killed,
            estimate: None,
            pauses: Vec::new(),
            stop: None,
            curve: self.curve.clone(),
            after_stop: false,
            failed: false,
            shortfall: None,
        }
    }
}
