//! Where a repository's removal stands: its closed set of states, and the
//! moves its operation's state may make.
use crate::operations::RepositoryOperations;
use shoal_protocol::state::RepositoryOperationKind;

shoal_states::states! {
    /// Where a repository's removal stands.
    RemovalState {
        /// Recorded before its spaces are removed, which refuses new work
        /// in the repository from then on.
        RemovingSpaces => "removing_spaces",
        /// Its spaces are gone, and its files are being deleted.
        DeletingFiles => "deleting_files",
    }
}

shoal_store::operation_lifecycle! {
    /// A repository's removal.
    pub RemovalSteps(RemovalState) of RepositoryOperations
    where kind = RepositoryOperationKind::Removal {
        RemovingSpaces => DeletingFiles;
    }
}
