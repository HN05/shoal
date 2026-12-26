use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{byte_counts::ByteCount, model::HeldBy};
use shoal_curves::{Curve, FifoUse, Recording};
use shoal_ids::{
    cache_claim_ids::CacheClaimId, execution_ids::ExecutionId, report_ids::ReportId,
    run_ids::RunId, space_ids::SpaceNumber,
};

/// What a run of a configured command runs: the command's definition as
/// the wrapper read it, before placeholders expand, and whether arguments
/// follow it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Configured {
    pub definition: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub forwarded_arguments: bool,
}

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
    /// Whether arguments follow the configured command this names, as
    /// `configured` says; none for any other command, which has them in its
    /// key, and where nothing says.
    pub fn arguments(&self, configured: Option<&Configured>) -> Option<bool> {
        match self {
            Self::Named(_) => Some(configured?.forwarded_arguments),
            Self::Argv(_) => None,
        }
    }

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Estimate {
    /// What admission counts the run at, in bytes, its margin included.
    pub memory: u64,
    pub source: EstimateSource,
    /// What `memory` adds to the central prediction for how far the
    /// predictions miss, none where nothing says how the estimate was made
    /// up, as for a recorded wait's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margin: Option<Margin>,
    /// How long a run is expected to take, none while that is unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<ExpectedDuration>,
}

impl Estimate {
    pub fn central(&self) -> u64 {
        let margin = self.margin.map_or(0, |margin| margin.memory);
        self.memory.saturating_sub(margin)
    }

    /// How long a run is expected to take, its margin included, none
    /// while that is unknown.
    pub fn runs_for(&self) -> Option<std::time::Duration> {
        self.duration.map(|duration| duration.total())
    }
}

/// How long a run is expected to take, as its key's runs set it: a central
/// prediction and a margin from how far those predictions missed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExpectedDuration {
    /// In seconds, its margin included.
    pub seconds: u64,
    /// What `seconds` adds to the central prediction for how far the
    /// predictions miss, in seconds.
    pub margin: u64,
    /// Whose runs its central prediction reads.
    pub source: EstimateSource,
    /// Whose prediction errors set its margin.
    pub errors: EstimateSource,
}

impl ExpectedDuration {
    pub fn total(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.seconds)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Margin {
    /// In bytes.
    pub memory: u64,
    pub errors: EstimateSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EstimateSource {
    Own,
    Family,
    Repository,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AdmitAs {
    #[default]
    New,
    /// Once protection stopped its run, the execution `stopped`, whose
    /// place in the queue it keeps where the daemon still knows it.
    /// `first_run` is the execution of its request's first run, which
    /// every rerun of that request shares.
    AfterStop {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stopped: Option<ExecutionId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        first_run: Option<ExecutionId>,
    },
    /// A run a package carried from another machine, which keeps the
    /// arrival `at` of its first request there.
    Arrived { at: crate::time::UnixTime },
    /// The run of `execution`, running already, whose wrapper lost the
    /// daemon that admitted it: admitted at once, only to that wrapper.
    /// Its tools still run the `jobs_at_start` an earlier daemon granted.
    /// `so_far` is the curve its wrapper recorded since the run started,
    /// none from a wrapper older than that report, until #6412.
    /// `first_run` is as for a run after a stop, where it is one.
    Running {
        execution: ExecutionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        jobs_at_start: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        so_far: Option<Recording>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        first_run: Option<ExecutionId>,
    },
}

impl AdmitAs {
    /// The execution of the first run of the request this run reruns
    /// after a stop: the run it names as first, else the run it follows.
    /// That fallback finds the first run only for the first rerun of a
    /// wrapper from before `first_run`, whose later reruns name the run
    /// before them.
    pub fn first_run(&self) -> Option<&ExecutionId> {
        match self {
            Self::AfterStop { stopped, first_run } => first_run.as_ref().or(stopped.as_ref()),
            Self::Running { first_run, .. } => first_run.as_ref(),
            Self::New | Self::Arrived { .. } => None,
        }
    }

    /// How the rerun after this run's execution `stopped` stopped is
    /// admitted: as a run of the same request.
    #[must_use]
    pub fn rerun_after(&self, stopped: Option<ExecutionId>) -> Self {
        let first_run = self.first_run().cloned().or_else(|| stopped.clone());
        Self::AfterStop { stopped, first_run }
    }
}

/// Daemon → wrapper frames about a command's admission, after the
/// [`AdmitCommand`](crate::protocol::QueueMethod::AdmitCommand) response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AdmissionFrame {
    Waiting {
        held: Option<HeldBy>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        estimate: Option<Estimate>,
    },
    /// Under `jobserver`, the wrapper runs the command with a jobserver
    /// of its own, without tokens until a [`Self::Grant`]. The command's
    /// build `tools` run `jobs_at_start` jobs where admission granted them,
    /// and what they cause outside its tree counts as its own. Under
    /// `cpu_quota`, its scope takes a core of CPU time for each of those
    /// jobs instead.
    Admitted {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        jobserver: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tools: Vec<BuildToolName>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        jobs_at_start: Option<u32>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        cpu_quota: bool,
        /// What holds the exclusive caches the command named, which its
        /// execution takes over as it registers.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cache_claim: Option<CacheClaimId>,
    },
    Grant {
        tokens: u32,
    },
    /// Protection stopped the command for `reason`: the wrapper stops it,
    /// then asks again to run it once it fits.
    Stop {
        reason: String,
    },
    /// Higher-ranked work, as `reason` says, took the command's memory: the
    /// wrapper freezes it and pushes its memory to swap, or stops it as for
    /// `Stop` where it cannot.
    Pause {
        reason: String,
    },
    Resume,
    /// The paused command was cancelled for `reason`: the wrapper thaws and
    /// stops it, and runs it no more.
    Cancel {
        reason: String,
    },
    /// The daemon recorded the run's end, which the wrapper sends again
    /// until it reads this, or kept the command a [`Self::End`] ended.
    Recorded,
    /// A stop of the command's space, as before a shutdown, ended it for
    /// `cause` while it waited: the wrapper sends its command line in a
    /// [`RunReport::Stopped`], which the daemon keeps for `shoal resume` of
    /// space `space` to list, and runs it no more.
    End {
        cause: crate::agent_ends::EndCause,
        space: SpaceNumber,
    },
}

/// What a pause freed of a command's RAM, without its active page cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RamFreed {
    /// As the pause began.
    pub held: ByteCount,
    /// Out of RAM already as the pause began.
    pub swapped: ByteCount,
    pub freed: ByteCount,
    pub took_ms: u64,
}

/// The exit code of a command its stop ended, as its SIGTERM would: that of
/// its wrapper, and the result of the handed run that ran it.
pub const ENDED_BY_STOP: i32 = 143;

/// Whether a pause that freed `freed` of `held` bytes lets its command stay
/// paused: at least half. Locked pages or full swap leave less.
pub fn pause_is_enough(held: u64, freed: u64) -> bool {
    held.saturating_sub(freed) <= held / 2
}

/// Wrapper → daemon frames about a command's admission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RunReport {
    Registered {
        execution: ExecutionId,
    },
    /// The memory the running command holds now, what of it is in swap,
    /// and what of it is active page cache, which outlasts the command. A
    /// paused command's `memory` leaves its swap out. `cpu_ms` is the CPU
    /// time it used since it started, none where that does not read, and
    /// `user_ms` what of it was in user mode, none where nothing tells that
    /// apart.
    /// `peak` and `jobs` are the most memory and jobs a read found since
    /// its previous report, as a curve's step keeps them; `jobs` is none
    /// where Shoal gives the command no concurrency.
    Using {
        memory: ByteCount,
        #[serde(default, skip_serializing_if = "is_zero")]
        swapped: ByteCount,
        #[serde(default, skip_serializing_if = "is_zero")]
        cached: ByteCount,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cpu_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "is_zero")]
        peak: ByteCount,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        jobs: Option<u32>,
    },
    Tokens(Tokens),
    /// The command line of the command an [`AdmissionFrame::End`] ended,
    /// with the handed run whose runner runs it, which ends with it.
    Stopped {
        argv: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run: Option<RunId>,
    },
    /// The paused command's memory went to swap, so its pause freed what
    /// it could: it holds `memory` in RAM and `swapped` in swap now.
    Reclaimed {
        memory: ByteCount,
        swapped: ByteCount,
    },
    /// A pause of the command freed `freed` of the `held` bytes it held,
    /// whether or not that was enough for it to stay paused. On Linux both
    /// count what was already in swap, and active page cache.
    PauseFreed {
        held: ByteCount,
        freed: ByteCount,
        /// None from a wrapper of an earlier release that outlived it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ram: Option<RamFreed>,
    },
    /// Its pause ended, as by a stop, before its memory was gone.
    PauseCut {
        ram: RamFreed,
    },
    /// `succeeded` says it exited with status 0, and `curve` holds its
    /// memory and CPU over time. `report` names this report, which the
    /// daemon records once however often the wrapper sends it.
    Ran {
        report: ReportId,
        peak: ByteCount,
        duration_ms: u64,
        end: RunEnd,
        #[serde(default)]
        succeeded: bool,
        oom_killed: bool,
        curve: Curve,
    },
}

impl RunReport {
    /// Whether it reports a run's end with exit status 0.
    pub fn succeeded(&self) -> bool {
        matches!(
            self,
            Self::Ran {
                succeeded: true,
                ..
            }
        )
    }
}

shoal_states::states!(
    /// A build tool whose concurrency Shoal sets as a run starts, named as
    /// the preset that sets the tool up.
    BuildToolName {
        Cargo => "cargo",
        Xcode => "xcode",
    }
);

/// `idle` tokens wait in the fifo; clients hold the rest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Tokens {
    /// What the wrapper takes circulation to, which a restarted daemon
    /// adopts.
    pub granted: u32,
    pub circulating: u32,
    pub idle: u32,
}

impl Tokens {
    /// A client runs one job without a token.
    pub fn jobs(self) -> u32 {
        1 + self.held()
    }

    pub fn held(self) -> u32 {
        self.circulating.saturating_sub(self.idle)
    }

    pub fn wants_more(self) -> bool {
        self.idle == 0
    }

    /// What the tokens show of whether the clients read the fifo: a held
    /// token was taken, and an idle one waits while no client takes it.
    pub fn fifo_use(self) -> FifoUse {
        match (self.held(), self.idle) {
            (1.., _) => FifoUse::Read,
            (0, 1..) => FifoUse::Ignored,
            (0, 0) => FifoUse::Unknown,
        }
    }
}

/// The least admission counted a run at while it ran by a prediction, and
/// how many earlier runs that prediction read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Predicted {
    pub least: ByteCount,
    pub from: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunEnd {
    Finished,
    Stopped,
}

fn is_zero(bytes: &ByteCount) -> bool {
    *bytes == ByteCount(0)
}

/// What Shoal stopped a command's run for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "cause", rename_all = "snake_case")]
pub enum CommandStop {
    /// Load protection, for the reading that passed its stop level.
    Protection {
        reading: crate::pressure::PressureReading,
    },
    /// Higher-ranked work took its memory where a pause could not free it.
    Displaced {
        /// The work that took it, none where the queue no longer names it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<Displacer>,
    },
    /// A pause for higher-ranked work outlasted its limit.
    LongPause,
}

/// Work that took a running command's memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Displacer {
    pub work: DisplacingWork,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<crate::model::SpaceRef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DisplacingWork {
    CiJob,
    Command,
    SeedBuild,
    Agent,
}

impl std::fmt::Display for CommandStop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Protection { reading } => write!(f, "load protection, {reading}"),
            Self::Displaced { by: None } => f.write_str("higher-ranked work took its memory"),
            Self::Displaced { by: Some(by) } => write!(f, "{by} took its memory"),
            Self::LongPause => f.write_str("its pause outlasted its limit"),
        }
    }
}

impl std::fmt::Display for Displacer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let work = match self.work {
            DisplacingWork::CiJob => "a CI job",
            DisplacingWork::Command => "a command",
            DisplacingWork::SeedBuild => "a seed build",
            DisplacingWork::Agent => "an agent",
        };
        match &self.space {
            Some(space) => write!(f, "{work} of {}", space.name),
            None => f.write_str(work),
        }
    }
}

#[cfg(test)]
mod tests;
