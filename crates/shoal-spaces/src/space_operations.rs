//! The spaces' operations table, which records where each multi-step
//! operation on a space stands, so that it resumes after a restart.
//! [`docs/design/daemon.md`](../../../../docs/design/daemon.md#operations-recorded-in-the-store)
//! says when a workflow keeps one.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::state::SpaceOperationKind;
use shoal_store::operations::OperationsTable;

use crate::conversions::Pending;

/// The table, which core's schema holds, since core's reads of the spaces'
/// agents name it.
pub enum SpaceOperations {}

impl OperationsTable for SpaceOperations {
    const TABLE: &'static str = "space_operations";
    type Subject = SpaceId;
    type Kind = SpaceOperationKind;
    type Record = SpaceOperationRecord;
}

shoal_store::stored_record! {
    /// The record of an operation on a space, one variant by kind.
    pub SpaceOperationRecord(Pending) in space_operations.record;
    samples = crate::conversions::pending::tests::samples();
}
