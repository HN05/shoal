//! Cargo follows the jobserver for its build, while nextest runs its tests
//! on threads of its own.
use std::ffi::OsString;

use shoal_protocol::runs::BuildToolName;

use super::{Applied, BuildTool, program};
use crate::presets::Preset;

pub(super) struct Cargo;

/// Nextest reads it below its own `--test-threads`.
const TEST_THREADS: &str = "NEXTEST_TEST_THREADS";

impl BuildTool for Cargo {
    fn name(&self) -> BuildToolName {
        BuildToolName::Cargo
    }

    fn preset(&self) -> Preset {
        Preset::Cargo
    }

    /// Only nextest's threads take it: a fixed count would hold a build's
    /// memory for jobs the jobserver gives it as memory frees. A script
    /// that runs nextest goes unseen.
    fn takes_concurrency(&self, command: &[String], _preset: bool) -> bool {
        program(command).is_some_and(|program| program == "cargo-nextest")
            || (program(command).is_some_and(|program| program == "cargo")
                && command.iter().any(|word| word == "nextest"))
    }

    fn follows_jobserver(&self) -> bool {
        true
    }

    fn apply(&self, jobs: u32, _command: &[OsString]) -> Applied {
        Applied {
            environment: vec![(TEST_THREADS, jobs.to_string())],
            arguments: Vec::new(),
        }
    }
}
