use crate::agent_operations::{AgentOperationKind, AgentOperations};

shoal_states::states! {
    RestartState {
        Waiting => "waiting",
        Begun => "begun",
        Settled => "settled",
        Renewing => "renewing",
        Resumed => "resumed",
    }
}

impl RestartState {
    pub fn under_way(self) -> bool {
        self != Self::Waiting
    }
}

shoal_store::operation_lifecycle! {
    /// One that was not delivered, or that the restart under way settled first,
    /// waits again.
    pub RestartSteps(RestartState) of AgentOperations where kind = AgentOperationKind::Restart {
        Waiting => Begun;
        Begun => Waiting, Settled, Resumed;
        Settled => Renewing, Resumed;
        Renewing => Resumed;
        Resumed => Settled;
    }
}
