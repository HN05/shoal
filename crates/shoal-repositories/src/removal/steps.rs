//! Where a repository's removal stands: its closed set of states, and the
//! moves its operation's state may make.
use shoal_protocol::state::RepositoryOperationKind;
use shoal_store::operations::OperationId;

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

shoal_store::lifecycle! {
    /// A repository's removal.
    pub RemovalSteps(RemovalState) in repository_operations.state by id: OperationId
    where kind = RepositoryOperationKind::Removal {
        RemovingSpaces => DeletingFiles;
    }
}
