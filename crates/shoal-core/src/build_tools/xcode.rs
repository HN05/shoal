//! `xcodebuild` reads neither the jobserver nor a CPU quota, so its flags
//! set its concurrency. Parallel testing boots simulator clones, whose
//! processes run under CoreSimulatorService outside the run's tree.
use std::ffi::OsString;

use shoal_protocol::runs::BuildToolName;

use super::{Applied, BuildTool, MemoryOutside, program};
use crate::presets::Preset;

mod simulators;

pub(super) struct Xcode;

/// The jobs the xcode preset's `xcodebuild` wrapper runs, for a command
/// that runs `xcodebuild` from a script.
pub(crate) const JOBS_VARIABLE: &str = "SHOAL_XCODEBUILD_JOBS";

/// Each destination runs its own test workers, so one destination at a
/// time keeps the workers at the granted jobs.
fn flags(jobs: u32) -> [(&'static str, u32); 3] {
    [
        ("-jobs", jobs),
        ("-parallel-testing-worker-count", jobs),
        ("-maximum-concurrent-test-simulator-destinations", 1),
    ]
}

impl BuildTool for Xcode {
    fn name(&self) -> BuildToolName {
        BuildToolName::Xcode
    }

    fn preset(&self) -> Preset {
        Preset::Xcode
    }

    /// The preset's wrapper reaches `xcodebuild` wherever a command runs it.
    fn takes_concurrency(&self, command: &[String], preset: bool) -> bool {
        preset || runs_xcodebuild(command)
    }

    fn follows_jobserver(&self) -> bool {
        false
    }

    fn apply(&self, jobs: u32, command: &[OsString]) -> Applied {
        let arguments = match runs_xcodebuild(command) {
            true => (flags(jobs).into_iter())
                .filter(|(flag, _)| !command.iter().any(|word| word == flag))
                .flat_map(|(flag, value)| [flag.to_owned(), value.to_string()])
                .collect(),
            false => Vec::new(),
        };
        Applied {
            environment: vec![(JOBS_VARIABLE, jobs.to_string())],
            arguments,
        }
    }

    fn memory_outside(&self) -> Option<Box<dyn MemoryOutside>> {
        simulators::Booted::from_now().map(|booted| Box::new(booted) as Box<dyn MemoryOutside>)
    }
}

fn runs_xcodebuild(command: &[impl AsRef<std::ffi::OsStr>]) -> bool {
    program(command).is_some_and(|program| program == "xcodebuild")
}

#[cfg(test)]
mod tests;
