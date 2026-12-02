//! The agent region: where a space's own agent is, from its queue entry to
//! its process and turn, through sleeps and stops.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::AgentRecords;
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

/// Where the space's own agent is. A sleep carries its cause as free text.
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
    Asleep {
        reason: String,
        /// Completes "wakes once …".
        wakes_when: String,
    },
    /// It stopped with a session saved, which waits for `shoal resume`.
    Stopped,
}

impl AgentStage {
    pub(super) fn of(records: &AgentRecords) -> Self {
        if records.restarting {
            return Self::Restarting;
        }
        if !records.executions.is_empty() {
            return Self::running(records);
        }
        if let Some(asleep) = &records.asleep {
            return Self::Asleep {
                reason: asleep.reason.clone(),
                wakes_when: asleep.wakes_when.clone(),
            };
        }
        match records.queued {
            Some(queued) => match queued.state {
                QueueState::Queued => Self::Queued { start: queued.kind },
                QueueState::Starting => Self::Starting { start: queued.kind },
                QueueState::Failed => Self::Failed,
            },
            None if records.recovery || records.last_session => Self::Stopped,
            None => Self::None,
        }
    }

    /// An agent with an execution: unknown while none has reattached since
    /// the daemon restarted.
    fn running(records: &AgentRecords) -> Self {
        match records.executions.contains(&ExecutionState::Running) {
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

    /// Whether the space has an agent of its own, which does its work
    /// instead of the one above it.
    pub fn own(&self) -> bool {
        *self != Self::None
    }
}

#[cfg(test)]
mod tests;
