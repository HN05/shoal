//! The agent region: where a space's own agent is, from its queue entry to
//! its process and turn, through sleeps and stops.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::AgentRecords;
use super::causes::SleepReason;
use crate::agent_ends::EndCause;
use crate::state::{AgentState, ExecutionState, QueueState};

shoal_states::states!(
    /// What a queued start of a space's agent starts.
    StartKind {
        /// A new agent.
        Launch => "launch",
        /// A stopped agent's session again.
        Restore => "restore",
    }
);

/// Where the space's own agent is. A sleep and a stop carry their cause,
/// which [`SleepReason`] and [`StopCause`](super::StopCause) map onto the
/// spec's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AgentStage {
    /// It has no agent, or its agent's sessions were discarded.
    None,
    /// A start waits in the agent queue.
    Queued { start: StartKind },
    /// The queue admitted a start whose agent has not registered yet.
    Starting { start: StartKind },
    /// Its launch failed, until a resume queues it again.
    Failed,
    Running {
        /// The turn state its agent last reported; none from an agent
        /// that reports none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn: Option<AgentState>,
    },
    /// A restart the daemon began replaces its agent.
    Restarting,
    /// The daemon restarted and its agent's wrapper has not reattached.
    Unknown,
    /// Shoal stopped it and restores it on its own.
    Asleep { cause: EndCause },
    /// It stopped with a session saved, which waits for `shoal resume`.
    Stopped {
        /// None for an agent that exited on its own.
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

    /// An agent with an execution, or one Shoal did not launch: unknown while
    /// no execution has reattached since the daemon restarted.
    fn running(records: &AgentRecords) -> Self {
        match records.untracked || records.executions.contains(&ExecutionState::Running) {
            true => Self::Running { turn: records.turn },
            false => Self::Unknown,
        }
    }

    /// Whether an agent process runs: one that reattached, restarts or has
    /// yet to reattach.
    pub fn runs(&self) -> bool {
        matches!(
            self,
            Self::Running { .. } | Self::Restarting | Self::Unknown
        )
    }

    /// The turn state its running agent last reported.
    pub fn turn(&self) -> Option<AgentState> {
        match self {
            Self::Running { turn } => *turn,
            _ => None,
        }
    }

    /// Whether Shoal stopped its agent and restores it on its own.
    pub fn asleep(&self) -> bool {
        matches!(self, Self::Asleep { .. })
    }

    /// What put its agent to sleep, as the spec names it.
    pub fn sleep_reason(&self) -> Option<SleepReason> {
        match self {
            Self::Asleep { cause } => Some(SleepReason::of(cause)),
            _ => None,
        }
    }

    /// Whether the space has an agent of its own, which does its work
    /// instead of the one above it.
    pub fn own(&self) -> bool {
        *self != Self::None
    }
}

#[cfg(test)]
mod tests;
