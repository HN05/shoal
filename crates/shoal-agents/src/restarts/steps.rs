//! Where a restart stands: its closed set of states, and the moves its
//! operation's state may make.
use shoal_store::operations::OperationId;

use crate::agent_operations::AgentOperationKind;

shoal_states::states! {
    /// Where a restart the daemon recorded stands.
    RestartState {
        /// It waits for the agent's turn to end, for its place in the line
        /// or for the restart under way, and nothing has stopped the agent
        /// for it yet.
        Waiting => "waiting",
        /// The daemon began it, so it goes on until the agent's restore
        /// applies its options, even across a daemon restart, or the agent
        /// goes.
        Begun => "begun",
    }
}

shoal_store::lifecycle! {
    /// A restart of a space's agent. One that was not delivered, or that
    /// the restart under way settled first, waits again.
    pub RestartSteps(RestartState) in agent_operations.state by id: OperationId
    where kind = AgentOperationKind::Restart {
        Waiting => Begun;
        Begun => Waiting;
    }
    schema = crate::SCHEMA;
}
