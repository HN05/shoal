//! What the store records of a space, read in one transaction, from which
//! its state is derived.
use shoal_ids::space_ids::SpaceId;

use super::StartKind;
use crate::model::{Asleep, Completion};
use crate::space_names::SpaceName;
use crate::state::{AgentState, ExecutionState, QueueState, WorkspaceState};
use crate::transfer::MovePhase;

/// What the store records of a space, as plain values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceSnapshot {
    /// A workspace's worktree state; none for a chat.
    pub worktree: Option<WorkspaceState>,
    /// How far the move that carries the space got, while one does.
    pub moving: Option<MovePhase>,
    pub agent: AgentRecords,
    /// What `shoal done` recorded.
    pub completion: Option<Completion>,
    /// Whether its progress records what blocks it.
    pub blocked: bool,
    pub claims: ClaimRecords,
}

impl SpaceSnapshot {
    /// A workspace whose worktree is in `state`, with nothing else recorded.
    pub fn workspace(state: WorkspaceState) -> Self {
        Self {
            worktree: Some(state),
            ..Self::chat()
        }
    }

    /// A chat with nothing else recorded.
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

/// What the agents' records hold of a space's own agent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentRecords {
    /// The states of the executions that run its agent, other than those
    /// whose restore waits in the queue.
    pub executions: Vec<ExecutionState>,
    /// The turn state its agent last reported.
    pub turn: Option<AgentState>,
    /// Whether an agent Shoal did not launch reports its turn there.
    pub untracked: bool,
    /// Whether a restart the daemon began replaces its agent.
    pub restarting: bool,
    /// Its agent's first entry in the agent queue, or its failed launch.
    pub queued: Option<PendingStart>,
    /// Why Shoal stopped its agent and what wakes it, while Shoal restores
    /// that agent on its own.
    pub asleep: Option<Asleep>,
    /// Whether it saved a stopped agent's record, which a restore starts
    /// from.
    pub recovery: bool,
    /// Whether it saved the last session of an agent the user stopped.
    pub last_session: bool,
    /// Why its saved agent stopped: its first stopped agent's, else its
    /// first last session's. None for an agent that exited on its own.
    pub stop_cause: Option<crate::agent_ends::EndCause>,
}

/// A start of a space's agent that the agent queue holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingStart {
    pub kind: StartKind,
    pub state: QueueState,
}

/// The claims on a space that other records than its agent's and its
/// work's make.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClaimRecords {
    /// Whether it is a task's.
    pub task: bool,
    pub held: bool,
    /// Whether a thread it opened here waits for its holder.
    pub waiting_thread: bool,
    pub pr_proposal: bool,
    pub push_request: bool,
    /// Whether a chat runs in its worktree.
    pub chat_running: bool,
    /// Whether a chat in its worktree saved a stopped agent's record, which
    /// restores there.
    pub chat_recovery: bool,
    /// Whether a conversion waits to restart its agent in the new place.
    pub converting: bool,
    /// Whether it looks for, or follows, the CI runs of a merge.
    pub merge_runs: bool,
    /// Whether an agent launch in it waits in the queue or starts.
    pub queued_launch: bool,
    /// The nearest space above whose completion asked for cleanup.
    pub completed_ancestor: Option<CompletedAncestor>,
    /// Whether cleanup waits for the PRs it watches.
    pub pr_watch: bool,
    /// Whether it is assigned an issue.
    pub issue: bool,
    /// The agent records of the spaces above it here, nearest first. The
    /// agent of the nearest with one of its own does its work while it has
    /// none.
    pub above: Vec<AgentRecords>,
    /// Whether a command Shoal tracks runs in it.
    pub running_commands: bool,
    pub leases: HeldLeases,
}

/// The leases a space holds that keep it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeldLeases {
    pub permits: bool,
    pub simulators: bool,
    /// Whether its containers may run.
    pub containers: bool,
}

/// A space above whose completion with cleanup takes the spaces below it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletedAncestor {
    pub id: SpaceId,
    pub name: SpaceName,
}
