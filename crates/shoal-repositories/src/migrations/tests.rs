use crate::operations::{RepositoryOperation, tests::samples};

shoal_store::schema_tests!(super::SCHEMA);

shoal_store::stored_record! {
    /// What core's operations table of repositories, which no build reads
    /// since its rows moved into records, keeps of a move or a removal.
    OperationTableRecord(RepositoryOperation) in repository_operations.record;
    samples = samples();
}
