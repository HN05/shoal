//! A `shoal run` command that its caller hands to a runner Shoal starts, so
//! that the run outlives the caller's process tree. `docs/design/queue.md`
//! says who owns such a run and how its result arrives.
use std::{collections::BTreeMap, path::PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::run_ids::RunId;

use crate::runs::{CommandKey, Configured};
use crate::time::UnixTime;

/// What a runner runs, as its caller would have run it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HandedRun {
    /// The command line, its placeholders expanded.
    pub command: Vec<String>,
    pub key: CommandKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configured: Option<Configured>,
    /// Run it at once, whatever the limits.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub now: bool,
    /// The directory inside the worktree that a direct command runs in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<PathBuf>,
    /// The caller's working directory, where the runner starts.
    pub working_directory: PathBuf,
    /// The caller's environment, without the secrets an agent launch
    /// exported.
    pub env: BTreeMap<String, String>,
}

/// The run a runner holds now, and the files its output goes to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StartedRun {
    pub run: RunId,
    pub output: RunOutput,
}

/// Where the daemon puts a run its caller offered a runner: in a runner,
/// for a process of an agent, whose stops would end the run, else in the
/// caller, as an attached run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Handing {
    Started(StartedRun),
    Attached,
}

/// The files a run's command writes its standard output and standard error
/// to, which a following client copies to its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunOutput {
    pub stdout: PathBuf,
    pub stderr: PathBuf,
}

impl RunOutput {
    /// The file beside the output where the runner writes the run's
    /// [`RunResult`] before it reports it, which the daemon reads once the
    /// runner exits.
    pub fn result(&self) -> PathBuf {
        self.stdout.with_extension("end")
    }
}

/// How a run ended: its command's exit code and how long the run took,
/// waits for memory included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunResult {
    pub code: i32,
    pub seconds: u64,
}

/// How a run ended, as its followers learn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunEnd {
    /// Its runner recorded the result.
    Finished(RunResult),
    /// Its runner exited without recording a result, as when it was killed,
    /// so the command's exit code is unknown.
    Lost { seconds: u64 },
}

impl RunEnd {
    /// The exit code of the client that followed the run. A lost run
    /// fails, since nothing says that its command succeeded.
    pub fn exit_code(self) -> i32 {
        match self {
            Self::Finished(result) => result.code,
            Self::Lost { .. } => 1,
        }
    }
}

/// A run that waited or ran in a space whose package carries it, which
/// the machine the space continues on runs again at its first arrival.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeptRun {
    /// The command line, its placeholders expanded.
    pub command: Vec<String>,
    pub key: CommandKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configured: Option<Configured>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub now: bool,
    /// The directory inside the worktree that a direct command runs in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<PathBuf>,
    /// The caller's working directory, relative to the worktree.
    pub working_directory: PathBuf,
    /// The variables the caller set beyond what every process of its
    /// machine and its space gets, which another machine gives its own
    /// values.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// When the run first asked for admission.
    pub arrived_at: UnixTime,
}
