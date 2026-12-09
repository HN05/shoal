use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::AgentRecords;
use super::causes::SleepReason;
use crate::agent_ends::EndCause;
use crate::state::{AgentState, QueueState};

shoal_states::states!(
    StartKind {
        Launch => "launch",
        Restore => "restore",
    }
);

/// A sleep and a stop carry their cause, which [`SleepReason`] and
/// [`StopCause`](super::StopCause) map onto the spec's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AgentStage {
    None,
    Queued {
        start: StartKind,
    },
    Starting {
        start: StartKind,
    },
    Failed,
    Running {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn: Option<AgentState>,
    },
    Restarting,
    Unknown,
    Asleep {
        cause: EndCause,
    },
    Stopped {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cause: Option<EndCause>,
    },
}

impl AgentStage {
    pub(super) fn of(records: &AgentRecords) -> Self {
        if records.restarting {
            return Self::Restarting;
        }
        // An admitted restore starts the agent again, even while the asleep
        // record and the wrapper that waited for it remain.
        if let Some(queued) = records
            .queued
            .filter(|queued| queued.state == QueueState::Starting)
        {
            return Self::Starting { start: queued.kind };
        }
        if !records.executions.is_empty() || records.untracked {
            return Self::running(records);
        }
        if let Some(asleep) = &records.asleep {
            return Self::Asleep {
                cause: asleep.cause.clone(),
            };
        }
        // A turn stays recorded only while what reported it runs, so a
        // command execution that reports turns, such as an agent started
        // through `shoal run`, runs an agent too.
        if let Some(turn) = records.turn {
            return Self::Running { turn: Some(turn) };
        }
        match records.queued {
            Some(queued) => match queued.state {
                QueueState::Queued => Self::Queued { start: queued.kind },
                QueueState::Starting => Self::Starting { start: queued.kind },
                QueueState::Failed => Self::Failed,
            },
            None if records.recovery || records.last_session => Self::Stopped {
                cause: records.stop_cause.clone(),
            },
            None => Self::None,
        }
    }

    fn running(records: &AgentRecords) -> Self {
        match records.untracked || records.executions.iter().any(|state| state.connected()) {
            true => Self::Running { turn: records.turn },
            false => Self::Unknown,
        }
    }

    pub fn runs(&self) -> bool {
        matches!(
            self,
            Self::Running { .. } | Self::Restarting | Self::Unknown
        )
    }

    pub fn turn(&self) -> Option<AgentState> {
        match self {
            Self::Running { turn } => *turn,
            _ => None,
        }
    }

    pub fn asleep(&self) -> bool {
        matches!(self, Self::Asleep { .. })
    }

    pub fn sleep_reason(&self) -> Option<SleepReason> {
        match self {
            Self::Asleep { cause } => Some(SleepReason::of(cause)),
            _ => None,
        }
    }

    pub fn own(&self) -> bool {
        *self != Self::None
    }
}

#[cfg(test)]
mod tests;
