//! Where each kind of conversion stands: its closed set of states, and the
//! moves its operation's state may make.
use shoal_protocol::state::SpaceOperationKind;
use shoal_store::operations::OperationId;

use super::pending::Pending;

shoal_states::states! {
    /// Where a chat's conversion into a workspace stands.
    ToWorkspaceState {
        /// The workspace replaced the chat's record, and its worktree is
        /// being made.
        Creating => "creating",
        /// Its preparation runs, post-setup hook included.
        Preparing => "preparing",
        /// Its preparation ended, and the agent moves once its turn ends.
        Prepared => "prepared",
        /// The chat's agent is handed over to the workspace, from which the
        /// conversion no longer turns back.
        HandingOver => "handing_over",
        /// The workspace is taken down and the chat given back, since its
        /// worktree was not made.
        Undoing => "undoing",
        /// The chat was not given back, or a retried creation or setup took
        /// the workspace over, and the agent moves once the workspace is
        /// repaired. The conversion no longer turns back.
        Repairing => "repairing",
        /// The agent was handed over, and restarts in the workspace unless
        /// its post-setup hook failed, which the user then hears of.
        Restarting => "restarting",
    }
}

shoal_states::states! {
    /// Where a conversion that waits for the agent's turn to end stands:
    /// a workspace's into a chat, or a switch to another agent tool.
    HandoffState {
        /// The agent's turn has yet to end, and nothing has changed yet.
        Waiting => "waiting",
        /// The space's work goes to the new place or agent tool, from which
        /// the conversion no longer turns back.
        HandingOff => "handing_off",
        /// The work went over, and the agent restarts in the new place or
        /// agent tool unless a stop held it.
        Restarting => "restarting",
    }
}

shoal_store::lifecycle! {
    /// A chat's conversion into a workspace. A stop hands the agent over
    /// in whatever step it finds.
    pub ToWorkspaceSteps(ToWorkspaceState) in space_operations.state by id: OperationId
    where kind = SpaceOperationKind::ToWorkspace {
        Creating => Preparing, Prepared, HandingOver, Undoing;
        Preparing => Prepared, HandingOver;
        Prepared => HandingOver;
        Undoing => Repairing;
        Repairing => HandingOver;
        HandingOver => Restarting;
    }
}

shoal_store::lifecycle! {
    /// A workspace's conversion into a chat.
    pub ToChatSteps(HandoffState) in space_operations.state by id: OperationId
    where kind = SpaceOperationKind::ToChat {
        Waiting => HandingOff;
        HandingOff => Restarting;
    }
}

shoal_store::lifecycle! {
    /// A switch of a space's work to another agent tool. The switch of a
    /// stopped agent hands the work over from its first step.
    pub ToAgentSteps(HandoffState) in space_operations.state by id: OperationId
    where kind = SpaceOperationKind::ToAgent {
        Waiting => HandingOff, Restarting;
        HandingOff => Restarting;
    }
}

/// Where a conversion stands, by its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    ToWorkspace(ToWorkspaceState),
    ToChat(HandoffState),
    ToAgent(HandoffState),
}

impl Step {
    /// Where the conversion `pending` records starts.
    pub fn first(pending: &Pending) -> Self {
        match pending {
            Pending::Workspace(_) => Self::ToWorkspace(ToWorkspaceState::Creating),
            Pending::Chat(_) => Self::ToChat(HandoffState::Waiting),
            Pending::Agent(_) => Self::ToAgent(HandoffState::Waiting),
        }
    }

    /// Whether the agent was handed over, and only its restart remains.
    pub fn restarts(self) -> bool {
        matches!(
            self,
            Self::ToWorkspace(ToWorkspaceState::Restarting)
                | Self::ToChat(HandoffState::Restarting)
                | Self::ToAgent(HandoffState::Restarting)
        )
    }
}

impl rusqlite::ToSql for Step {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        match self {
            Self::ToWorkspace(state) => state.to_sql(),
            Self::ToChat(state) | Self::ToAgent(state) => state.to_sql(),
        }
    }
}
