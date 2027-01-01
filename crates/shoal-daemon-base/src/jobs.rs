use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId};
use shoal_protocol::agent_ends::{EndCause, EndingSignal, Load, SessionEnd, SignalTarget};
use shoal_protocol::protocol::SessionSignal;
use shoal_protocol::state::QueueState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdmittedJob {
    pub may_use: Option<u64>,
    pub band: shoal_protocol::rank::Band,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct JobCost {
    pub estimate: Option<shoal_protocol::runs::Estimate>,
    pub jobs: Option<crate::run_usage::Jobs>,
    pub predicted_floor: Option<u64>,
}

impl JobCost {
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

    /// A job under a jobserver keeps its whole estimate, which counts it until
    /// its wrapper reports how many jobs it runs.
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

    pub fn memory(&self) -> Option<u64> {
        self.estimate.map(|estimate| estimate.memory)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceJob {
    pub entry: QueueEntryId,
    pub state: QueueState,
    pub repository: RepositoryId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobStop {
    Stop,
    DaemonStop,
    SystemShutdown,
    Sleep,
    Pause,
    Removal,
    Overrun,
    Untaken,
    Overload(Load),
    DiskSpace {
        path: std::path::PathBuf,
        free_bytes: u64,
        stop_gib: u64,
        resume_gib: u64,
    },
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
