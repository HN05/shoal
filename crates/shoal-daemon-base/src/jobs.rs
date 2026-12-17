//! The cost the agent queue weighs for a CI job, the job entry of a space
//! and what stopped a job's runner, which the runner, the agents and the
//! daemon share.
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId};
use shoal_protocol::agent_ends::{EndCause, EndingSignal, Load, SessionEnd, SignalTarget};
use shoal_protocol::protocol::SessionSignal;
use shoal_protocol::state::QueueState;

/// What admission let a CI job start with, which its claim keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdmittedJob {
    /// The bytes an idle machine let it use as its margin gave way to
    /// memory outside Shoal, none where its whole estimate fit.
    pub may_use: Option<u64>,
    /// The band it ranked in, which its jobs' grants compare with a
    /// booking's: the stop order ranks no running job.
    pub band: shoal_protocol::rank::Band,
}

/// What a CI job is expected to use, as its earlier runs estimate it,
/// `None` while its estimate is unknown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct JobCost {
    pub estimate: Option<shoal_protocol::runs::Estimate>,
    /// What its key's runs say of its jobs, where it runs under a
    /// jobserver.
    pub jobs: Option<crate::run_usage::Jobs>,
    /// What a running job under a jobserver is predicted to need at one
    /// job, its margin included, which its jobs count at no less than
    /// once its wrapper reports them.
    pub predicted_floor: Option<u64>,
}

impl JobCost {
    /// A cost that counts the job at `memory` bytes, as a probe or a
    /// recorded wait does, which keeps nothing of what made up the
    /// estimate.
    pub fn counted_at(memory: u64) -> Self {
        let estimate = shoal_protocol::runs::Estimate {
            memory,
            source: shoal_protocol::runs::EstimateSource::Own,
            margin: None,
            duration: None,
        };
        Self {
            estimate: Some(estimate),
            jobs: None,
            predicted_floor: None,
        }
    }

    /// The cost of a running job that `prediction` predicts, where it
    /// predicts one: each job's under a jobserver, else its whole run's,
    /// neither above what its key's runs say, with the prediction's
    /// margin. A job under a jobserver keeps its whole estimate, which
    /// counts it until its wrapper reports how many jobs it runs.
    pub fn predicted(self, prediction: Option<shoal_curves::Prediction>) -> Self {
        let (Some(prediction), Some(estimate)) = (prediction, self.estimate) else {
            return self;
        };
        let whole_run = crate::run_usage::predicted(&estimate, &prediction);
        let Some(jobs) = self.jobs else {
            return self.recounted(whole_run.memory, whole_run.margin);
        };
        Self {
            jobs: Some(jobs.predicted(prediction)),
            predicted_floor: Some(whole_run.memory),
            ..self
        }
    }

    /// The cost counted at `memory` bytes, `margin` of them for how far
    /// its predictions miss, the rest of its estimate kept.
    fn recounted(self, memory: u64, margin: u64) -> Self {
        let estimate = (self.estimate).map(|estimate| shoal_protocol::runs::Estimate {
            memory,
            margin: (estimate.margin).map(|kept| shoal_protocol::runs::Margin {
                memory: margin,
                ..kept
            }),
            ..estimate
        });
        Self { estimate, ..self }
    }

    /// The bytes admission counts the job at, none while its estimate is
    /// unknown.
    pub fn memory(&self) -> Option<u64> {
        self.estimate.map(|estimate| estimate.memory)
    }
}

/// The job entry that names a space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceJob {
    pub entry: QueueEntryId,
    pub state: QueueState,
    pub repository: RepositoryId,
}

/// What stopped a job's runner, as Shoal's log names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobStop {
    /// `shoal stop` of its workspace.
    Stop,
    /// `shoal daemon stop`.
    DaemonStop,
    /// The stop before a system shutdown.
    SystemShutdown,
    /// The machine going to sleep.
    Sleep,
    /// The user pausing the machine.
    Pause,
    /// The removal of its workspace.
    Removal,
    /// Its runner outliving its finished run.
    Overrun,
    /// Its job going to another runner, or ending before any took it.
    Untaken,
    /// Load protection, for the load it names.
    Overload(Load),
    DiskSpace {
        path: std::path::PathBuf,
        free_bytes: u64,
        stop_gib: u64,
        resume_gib: u64,
    },
    /// A signal ending its wrapper's session, as a logout or a shutdown
    /// sends.
    Signal(shoal_protocol::protocol::SessionSignal),
}

impl std::fmt::Display for JobStop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Stop => f.write_str("shoal stop"),
            Self::DaemonStop => f.write_str("shoal daemon stop"),
            Self::SystemShutdown => f.write_str("the system shutting down"),
            Self::Sleep => f.write_str("the machine going to sleep"),
            Self::Pause => f.write_str("the machine's pause"),
            Self::Removal => f.write_str("its workspace's removal"),
            Self::Overrun => f.write_str("its runner outliving its finished run"),
            Self::Untaken => f.write_str("its job going to another runner or ending untaken"),
            Self::DiskSpace { path, .. } => write!(f, "critical disk space at {}", path.display()),
            Self::Overload(load) => f.write_str(load.describe()),
            Self::Signal(signal) => write!(f, "{signal} to its wrapper"),
        }
    }
}

impl JobStop {
    /// The cause of an agent's stop this stop of a job's runner is.
    pub fn cause(self) -> EndCause {
        match self {
            Self::Stop => EndCause::UserStop,
            Self::DaemonStop => EndCause::DaemonStop,
            Self::SystemShutdown => EndCause::Shutdown,
            Self::Sleep => EndCause::MachineSleep,
            Self::Pause => EndCause::MachinePause,
            Self::Removal => EndCause::Removal,
            Self::Overrun => EndCause::JobRunFinished,
            Self::Untaken => EndCause::JobUntaken,
            Self::DiskSpace {
                path,
                free_bytes,
                stop_gib,
                resume_gib,
            } => EndCause::DiskSpace {
                path,
                free_bytes,
                stop_gib,
                resume_gib,
            },
            Self::Overload(load) => EndCause::Pressure {
                load,
                reading: None,
            },
            Self::Signal(signal) => EndCause::Signal(SessionEnd {
                signal: match signal {
                    SessionSignal::Hangup => EndingSignal::Hangup,
                    SessionSignal::Terminate => EndingSignal::Terminate,
                },
                reached: SignalTarget::Wrapper,
            }),
        }
    }
}

#[cfg(test)]
mod tests;
