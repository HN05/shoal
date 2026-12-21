use crate::operations::RepositoryOperations;
use shoal_protocol::state::RepositoryOperationKind;

shoal_states::states! {
    RemovalState {
        /// Refuses new work in the repository from then on.
        RemovingSpaces => "removing_spaces",
        DeletingFiles => "deleting_files",
    }
}

shoal_store::operation_lifecycle! {
    pub RemovalSteps(RemovalState) of RepositoryOperations
    where kind = RepositoryOperationKind::Removal {
        RemovingSpaces => DeletingFiles;
    }
}
