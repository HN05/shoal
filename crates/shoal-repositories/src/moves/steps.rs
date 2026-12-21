use crate::operations::RepositoryOperations;
use shoal_protocol::state::RepositoryOperationKind;

shoal_states::states! {
    MoveState {
        /// Recorded before the directory moves: the records still name the
        /// source.
        Moving => "moving",
        /// The move did not complete, and the reserved destination is
        /// being removed before the workspaces return to their states.
        RollingBack => "rolling_back",
        /// The records name the destination, from which the move no longer
        /// turns back: the source goes and the worktrees are reconnected.
        Switched => "switched",
    }
}

shoal_store::operation_lifecycle! {
    pub MoveSteps(MoveState) of RepositoryOperations
    where kind = RepositoryOperationKind::Move {
        Moving => RollingBack, Switched;
    }
}
