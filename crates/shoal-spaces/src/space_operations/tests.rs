use super::*;
use crate::conversions::steps::Step;
use crate::merges::record::MergeState;
use crate::preparations::record::PreparationState;
use crate::time::UnixTime;
use crate::transfer::MovePhase;
use crate::unmerges::record::UnmergeState;

/// The records of each kind of operation: the conversions, the moves under
/// way, the moves that wait, the preparations, the merges and the unmerges.
fn records() -> Vec<SpaceOperation> {
    let conversions = crate::conversions::pending::tests::samples().into_iter();
    let moves = crate::spaces::export::records::tests::samples().into_iter();
    let waiting = crate::spaces::export::records::tests::waiting().into_iter();
    let preparations = crate::preparations::tests::samples().into_iter();
    let unmerges = crate::unmerges::tests::samples().into_iter();
    let merges = crate::merges::tests::samples().into_iter();
    (conversions.map(SpaceOperation::Conversion))
        .chain(moves.map(|moved| SpaceOperation::Move(Box::new(moved))))
        .chain(waiting.map(|waits| SpaceOperation::Waiting(Box::new(waits))))
        .chain(preparations.map(|preparing| SpaceOperation::Preparation(Box::new(preparing))))
        .chain(unmerges.map(|unmerging| SpaceOperation::Unmerge(Box::new(unmerging))))
        .chain(merges.map(|merging| SpaceOperation::Merge(Box::new(merging))))
        .collect()
}

/// Operations on spaces as their kind holds them, one for each record, the
/// last claimed.
pub(super) fn operations() -> Vec<SpaceOperationRecord> {
    let mut operations: Vec<SpaceOperationRecord> = (records().into_iter().enumerate())
        .map(|(index, record)| {
            let (kind, state) = match &record {
                SpaceOperation::Conversion(pending) => {
                    (pending.kind(), Step::first(pending).to_string())
                }
                SpaceOperation::Move(_) => {
                    (SpaceOperationKind::Move, MovePhase::Packing.to_string())
                }
                SpaceOperation::Waiting(_) => {
                    (SpaceOperationKind::Move, MovePhase::Waiting.to_string())
                }
                SpaceOperation::Preparation(_) => (
                    SpaceOperationKind::Preparation,
                    PreparationState::Starting.to_string(),
                ),
                SpaceOperation::Merge(_) => {
                    (SpaceOperationKind::Merge, MergeState::Merging.to_string())
                }
                SpaceOperation::Unmerge(_) => (
                    SpaceOperationKind::Unmerge,
                    UnmergeState::Moving.to_string(),
                ),
            };
            let space = SpaceId::from(format!("space-{index}"));
            let id = i64::try_from(index).unwrap() + 1;
            StoredOperation::new(id, space, kind, state, record, UnixTime::from_seconds(1))
        })
        .collect();
    let last = operations.pop().unwrap();
    operations.push(last.claimed_by(7));
    operations
}

shoal_store::stored_record! {
    /// What core's space_operations table keeps of an operation beside its
    /// subject, kind and state. No code reads it since the operations moved
    /// into records: core keeps the table, which the spaces' migration
    /// reads, until the floor passes that migration.
    OperationColumn(SpaceOperation) in space_operations.record;
    samples = records();
}
