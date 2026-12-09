//! The `shoal run` commands the daemon admits by their measured memory:
//! what tells one command's runs apart from another's, and what the
//! wrapper and the daemon say to each other about a run's admission.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::model::HeldBy;
use shoal_ids::{execution_ids::ExecutionId, report_ids::ReportId};

/// What tells the runs of a `shoal run` command apart, whose peaks one
/// estimate reads: a configured command's name, whatever arguments follow
/// it, or the exact arguments of `shoal run -- …`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CommandKey {
    Named(String),
    Argv(Vec<String>),
}

impl std::fmt::Display for CommandKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Named(name) => f.write_str(name),
            Self::Argv(argv) => f.write_str(&argv.join(" ")),
        }
    }
}

impl CommandKey {
    /// The program and the words before its first option, which the runs
    /// of its other arguments share: `cargo nextest run` of
    /// `cargo nextest run -E …`. A configured command has none.
    pub fn family(&self) -> Option<&[String]> {
        let Self::Argv(argv) = self else {
            return None;
        };
        let options = (argv.iter().skip(1))
            .position(|word| word.starts_with('-'))
            .map_or(argv.len(), |option| option + 1);
        Some(&argv[..options])
    }
}

/// What a build's run, a command's, a CI job's or a seed build's, is
/// expected to use, and whose runs say so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Estimate {
    /// What admission counts the run at, in bytes, its margin included.
    pub memory: u64,
    /// Whose runs its central prediction reads.
    pub source: EstimateSource,
    /// What `memory` adds to the central prediction for how far the
    /// predictions miss, none where nothing says how the estimate was made
    /// up, as for a recorded wait's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margin: Option<Margin>,
}

impl Estimate {
    /// The central prediction, `memory` without its margin.
    pub fn central(&self) -> u64 {
        let margin = self.margin.map_or(0, |margin| margin.memory);
        self.memory.saturating_sub(margin)
    }
}

/// The share of an estimate that covers how far its key's predictions
/// miss.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Margin {
    /// In bytes.
    pub memory: u64,
    /// Whose prediction errors set it.
    pub errors: EstimateSource,
}

/// Whose runs a part of an estimate reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EstimateSource {
    /// Its own key's.
    Own,
    /// Its family's, while its own key has too few runs.
    Family,
    /// The repository's, while its family has too few runs too.
    Repository,
}

/// How a command asks for admission.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AdmitAs {
    /// A new run, which waits until it fits.
    #[default]
    New,
    /// A run again after protection stopped it, which waits for healthy
    /// readings too.
    AfterStop,
    /// The run of `execution`, running already, whose wrapper lost the
    /// daemon that admitted it: admitted at once, only to that wrapper.
    Running { execution: ExecutionId },
}

/// Daemon → wrapper frames about a command's admission, after the
/// [`AdmitCommand`](crate::protocol::QueueMethod::AdmitCommand) response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AdmissionFrame {
    /// The command waits; `held` says for what at the last admission pass,
    /// none before one has weighed it, and `estimate` what it is expected
    /// to use, none before its repository has run a command.
    Waiting {
        held: Option<HeldBy>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        estimate: Option<Estimate>,
    },
    /// The command may run, and holds its admission until it ends.
    Admitted,
    /// Protection stopped the command for `reason`: the wrapper stops it,
    /// then asks again to run it once it fits.
    Stop { reason: String },
    /// Higher-ranked work, as `reason` says, took the command's memory: the
    /// wrapper freezes it and pushes its memory to swap, or stops it as for
    /// `Stop` where it cannot.
    Pause { reason: String },
    /// The paused command fits again: the wrapper thaws it.
    Resume,
    /// The paused command was cancelled for `reason`: the wrapper thaws and
    /// stops it, and runs it no more.
    Cancel { reason: String },
    /// The daemon recorded the run's end, which the wrapper sends again
    /// until it reads this.
    Recorded,
}

/// Wrapper → daemon frames about an admitted command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RunReport {
    /// The run registered as `execution`, whose processes take its place
    /// in the kernel's OOM scores.
    Registered { execution: ExecutionId },
    /// The memory, in bytes, the running command holds now, and what of it
    /// is in swap. A paused command's `memory` leaves its swap out.
    Using {
        memory: u64,
        #[serde(default, skip_serializing_if = "is_zero")]
        swapped: u64,
    },
    /// The paused command's memory went to swap, so its pause freed what
    /// it could: it holds `memory` bytes in RAM and `swapped` in swap now.
    Reclaimed { memory: u64, swapped: u64 },
    /// The run ended: the most memory it held, how long it ran, whether it
    /// ran to its own end rather than being stopped or interrupted, and
    /// whether the kernel's OOM killer killed a process of it. `report`
    /// names this report, which the daemon records once however often the
    /// wrapper sends it.
    Ran {
        report: ReportId,
        peak: u64,
        duration_ms: u64,
        whole: bool,
        oom_killed: bool,
    },
}

fn is_zero(bytes: &u64) -> bool {
    *bytes == 0
}

#[cfg(test)]
mod tests;
