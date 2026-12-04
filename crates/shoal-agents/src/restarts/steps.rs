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
        /// The daemon began it and stops the agent for it, so it goes on
        /// even across a daemon restart until the agent runs again or goes.
        /// A newer request joins it.
        Begun => "begun",
        /// The agent's wrapper took how the restart starts the agent again
        /// and with what permissions, which a newer request no longer
        /// changes.
        Settled => "settled",
        /// The agent's wrapper finished, and a new wrapper starts the agent
        /// from its record.
        Renewing => "renewing",
        /// The agent's restore applied the restart's options, in its
        /// wrapper or a new one, and the restart ends once the agent runs.
        Resumed => "resumed",
    }
}

impl RestartState {
    /// Whether the daemon carries the restart out: from its begin until
    /// the agent runs again.
    pub fn under_way(self) -> bool {
        self != Self::Waiting
    }
}

shoal_store::lifecycle! {
    /// A restart of a space's agent. One that was not delivered, or that
    /// the restart under way settled first, waits again.
    pub RestartSteps(RestartState) in agent_operations.state by id: OperationId
    where kind = AgentOperationKind::Restart {
        Waiting => Begun;
        Begun => Waiting, Settled, Resumed;
        Settled => Renewing, Resumed;
        Renewing => Resumed;
        Resumed => Settled;
    }
    schema = crate::SCHEMA;
}
