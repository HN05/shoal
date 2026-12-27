use shoal_ids::space_ids::SpaceId;

use super::StartKind;
use crate::model::{Asleep, Completion};
use crate::space_names::SpaceName;
use crate::state::{AgentState, ExecutionState, QueueState, WorkspaceState};
use crate::transfer::MovePhase;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceSnapshot {
    pub worktree: Option<WorkspaceState>,
    pub moving: Option<MovePhase>,
    pub agent: AgentRecords,
    pub completion: Option<Completion>,
    pub blocked: bool,
    pub claims: ClaimRecords,
}

impl SpaceSnapshot {
    pub fn workspace(state: WorkspaceState) -> Self {
        Self {
            worktree: Some(state),
            ..Self::chat()
        }
    }

    pub fn chat() -> Self {
        Self {
            worktree: None,
            moving: None,
            agent: AgentRecords::default(),
            completion: None,
            blocked: false,
            claims: ClaimRecords::default(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentRecords {
    /// The states of the executions that run its agent, other than those
    /// whose restore waits in the queue.
    pub executions: Vec<ExecutionState>,
    pub turn: Option<AgentState>,
    pub untracked: bool,
    pub restarting: bool,
    pub queued: Option<PendingStart>,
    pub asleep: Option<Asleep>,
    pub recovery: bool,
    pub last_session: bool,
    /// Why its saved agent stopped: its first stopped agent's, else its
    /// first last session's. None for an agent that exited on its own.
    pub stop_cause: Option<crate::agent_ends::EndCause>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingStart {
    pub kind: StartKind,
    pub state: QueueState,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClaimRecords {
    pub task: bool,
    pub held: bool,
    pub waiting_thread: bool,
    pub pr_proposal: bool,
    pub push_request: bool,
    pub converting: bool,
    pub merge_runs: bool,
    /// It watches PRs, and its removal would take a worktree it works outside
    /// of and others are stacked on.
    pub stacked_base: bool,
    pub queued_launch: bool,
    pub completed_ancestor: Option<CompletedAncestor>,
    pub pr_watch: bool,
    pub issue: bool,
    /// The agent records of the spaces above it here, nearest first. The
    /// agent of the nearest with one of its own does its work while it has
    /// none.
    pub above: Vec<AgentRecords>,
    pub running_commands: bool,
    pub leases: HeldLeases,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeldLeases {
    pub permits: bool,
    pub simulators: bool,
    pub containers: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletedAncestor {
    pub id: SpaceId,
    pub name: SpaceName,
}
