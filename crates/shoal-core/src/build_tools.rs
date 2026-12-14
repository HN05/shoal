//! The build tools whose concurrency Shoal sets as a run starts, each behind
//! [`BuildTool`] in a module of its own. `docs/design/queue.md` gives the
//! rules under Concurrency at start.
use std::ffi::OsString;

use anyhow::Result;
use shoal_protocol::runs::{BuildToolName, Concurrency};

use crate::presets::Preset;

mod cargo;
pub(crate) mod xcode;

pub trait BuildTool: Sync {
    fn name(&self) -> BuildToolName;

    fn preset(&self) -> Preset;

    /// Whether a run of `command` reaches the tool, where `preset` says its
    /// repository sets the tool's preset up.
    fn takes_concurrency(&self, command: &[String], preset: bool) -> bool;

    fn follows_jobserver(&self) -> bool;

    /// What makes the tool in `command` run `jobs` jobs at once.
    fn apply(&self, jobs: u32, command: &[OsString]) -> Applied;

    /// What reads the memory a run causes outside its process tree, which
    /// the run's own readings miss; none where the tool causes none.
    fn memory_outside(&self) -> Option<Box<dyn MemoryOutside>> {
        None
    }
}

/// Follows what a run caused outside its process tree since this began.
pub trait MemoryOutside: Send {
    /// In bytes.
    fn read(&mut self) -> Result<u64>;
}

/// The variables a run takes where its environment lacks them, and the
/// arguments its command takes after its own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Applied {
    pub environment: Vec<(&'static str, String)>,
    pub arguments: Vec<String>,
}

const TOOLS: &[&dyn BuildTool] = &[&cargo::Cargo, &xcode::Xcode];

pub fn named(name: BuildToolName) -> &'static dyn BuildTool {
    *TOOLS
        .iter()
        .find(|tool| tool.name() == name)
        .expect("every build tool name has its tool")
}

/// The tools a run of `command` takes its concurrency through, in a
/// repository that sets `presets` up.
pub fn taking_concurrency(presets: &[Preset], command: &[String]) -> Vec<BuildToolName> {
    (TOOLS.iter())
        .filter(|tool| tool.takes_concurrency(command, presets.contains(&tool.preset())))
        .map(|tool| tool.name())
        .collect()
}

/// Every run follows a jobserver but one whose tools all ignore it.
pub fn follows_jobserver(tools: &[BuildToolName]) -> bool {
    tools.is_empty() || tools.iter().any(|tool| named(*tool).follows_jobserver())
}

/// What runs `command` at `concurrency`, from each of its tools.
pub fn apply(concurrency: &Concurrency, command: &[OsString]) -> Applied {
    let mut applied = Applied::default();
    for tool in &concurrency.tools {
        let Applied {
            environment,
            arguments,
        } = named(*tool).apply(concurrency.jobs, command);
        applied.environment.extend(environment);
        applied.arguments.extend(arguments);
    }
    applied
}

/// The readers of what `concurrency`'s tools cause outside a run.
pub fn memory_outside(concurrency: &Concurrency) -> Vec<Box<dyn MemoryOutside>> {
    (concurrency.tools.iter())
        .filter_map(|tool| named(*tool).memory_outside())
        .collect()
}

/// The file name of the program `command` runs.
fn program(command: &[impl AsRef<std::ffi::OsStr>]) -> Option<&std::ffi::OsStr> {
    let program = std::path::Path::new(command.first()?.as_ref());
    program.file_name()
}

#[cfg(test)]
mod tests;
