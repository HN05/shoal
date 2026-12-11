//! The references of the agents' record kinds to the rows they go with: a
//! space's or an execution's, which removing removes them.
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, RecordedExecutionKind};

/// A record that goes with the space it belongs to.
pub(crate) trait OfSpace {
    fn space_id(&self) -> &SpaceId;
}

/// A record that goes with the execution it belongs to.
pub(crate) trait OfExecution {
    fn execution_id(&self) -> &ExecutionId;
}

/// The reference of a record to its space.
pub(crate) const fn space<R: OfSpace>() -> Reference<R> {
    Reference::kind::<shoal_store::space_records::SpaceKind>(
        "space",
        space_key::<R>,
        OnRemove::Cascade,
    )
}

/// The reference of a record to its execution.
pub(crate) const fn execution<R: OfExecution>() -> Reference<R> {
    let key = execution_key::<R>;
    Reference::kind::<RecordedExecutionKind>("execution", key, OnRemove::Cascade)
}

fn space_key<R: OfSpace>(record: &R) -> Option<Key> {
    Some(Key::new(record.space_id().as_str()))
}

fn execution_key<R: OfExecution>(record: &R) -> Option<Key> {
    Some(Key::new(record.execution_id().as_str()))
}
