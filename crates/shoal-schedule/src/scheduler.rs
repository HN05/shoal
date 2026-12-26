use shoal_protocol::{
    priority::Priority,
    rank::{QueueRank, Tier},
};

use crate::stopping::StopOrder;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};

use super::snapshot::Snapshot;

pub trait Scheduler {
    fn rank(&self, snapshot: &Snapshot) -> Vec<Ranked>;

    fn spaces_in_order(&self, snapshot: &Snapshot, ids: &[SpaceId]) -> Vec<(SpaceId, Priority)>;

    fn stop_order(&self, snapshot: &Snapshot) -> StopOrder;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ranked {
    pub id: QueueEntryId,
    pub name: String,
    pub rank: QueueRank,
    /// The tier its work has before it takes rank from other work.
    pub base: Tier,
    /// The caches of its repository whose seed build, which waits or runs,
    /// it starts from and waits for, and which then goes first.
    pub awaited_seeds: Vec<String>,
}
