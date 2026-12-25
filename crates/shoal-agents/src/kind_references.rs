use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, RecordedExecutionKind};

pub(crate) trait OfSpace {
    fn space_id(&self) -> &SpaceId;
}

pub(crate) trait OfExecution {
    fn execution_id(&self) -> &ExecutionId;
}

pub(crate) const fn space<R: OfSpace>() -> Reference<R> {
    Reference::kind::<shoal_store::space_records::SpaceKind>(
        "space",
        space_key::<R>,
        OnRemove::Cascade,
    )
}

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
