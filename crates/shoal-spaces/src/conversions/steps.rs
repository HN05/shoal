use shoal_protocol::state::SpaceOperationKind;

use super::pending::Pending;
use crate::space_operations::SpaceOperations;

shoal_states::states! {
    ToWorkspaceState {
        Creating => "creating",
        Preparing => "preparing",
        Prepared => "prepared",
        /// From here the conversion no longer turns back.
        HandingOver => "handing_over",
        Undoing => "undoing",
        /// The conversion no longer turns back.
        Repairing => "repairing",
        Restarting => "restarting",
    }
}

shoal_states::states! {
    HandoffState {
        Waiting => "waiting",
        /// From here the conversion no longer turns back.
        HandingOff => "handing_off",
        Restarting => "restarting",
    }
}

shoal_store::operation_lifecycle! {
    pub ToWorkspaceSteps(ToWorkspaceState) of SpaceOperations
    where kind = SpaceOperationKind::ToWorkspace {
        Creating => Preparing, Prepared, HandingOver, Undoing;
        Preparing => Prepared, HandingOver;
        Prepared => HandingOver;
        Undoing => Repairing;
        Repairing => HandingOver;
        HandingOver => Restarting;
    }
}

shoal_store::operation_lifecycle! {
    pub ToChatSteps(HandoffState) of SpaceOperations
    where kind = SpaceOperationKind::ToChat {
        Waiting => HandingOff;
        HandingOff => Restarting;
    }
}

shoal_store::operation_lifecycle! {
    pub ToAgentSteps(HandoffState) of SpaceOperations
    where kind = SpaceOperationKind::ToAgent {
        Waiting => HandingOff, Restarting;
        HandingOff => Restarting;
    }
}

shoal_store::operation_lifecycle! {
    pub ToDirectorySteps(HandoffState) of SpaceOperations
    where kind = SpaceOperationKind::ToDirectory {
        Waiting => HandingOff, Restarting;
        HandingOff => Restarting;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    ToWorkspace(ToWorkspaceState),
    ToChat(HandoffState),
    ToAgent(HandoffState),
    ToDirectory(HandoffState),
}

impl Step {
    pub fn first(pending: &Pending) -> Self {
        match pending {
            Pending::Workspace(_) => Self::ToWorkspace(ToWorkspaceState::Creating),
            Pending::Chat(_) => Self::ToChat(HandoffState::Waiting),
            Pending::Agent(_) => Self::ToAgent(HandoffState::Waiting),
            Pending::Directory(_) => Self::ToDirectory(HandoffState::Waiting),
        }
    }

    pub fn restarts(self) -> bool {
        matches!(
            self,
            Self::ToWorkspace(ToWorkspaceState::Restarting)
                | Self::ToChat(HandoffState::Restarting)
                | Self::ToAgent(HandoffState::Restarting)
                | Self::ToDirectory(HandoffState::Restarting)
        )
    }
}

impl std::fmt::Display for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ToWorkspace(state) => state.fmt(f),
            Self::ToChat(state) | Self::ToAgent(state) | Self::ToDirectory(state) => state.fmt(f),
        }
    }
}
