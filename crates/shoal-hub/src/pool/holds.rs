//! The room this daemon run holds for its bids, and until when. Kept in
//! memory, so a restart ends every hold its bids had.
use std::{
    collections::{HashMap, HashSet},
    sync::Mutex,
    time::Duration,
};

use shoal_ids::{
    bid_ids::BidId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::{hub::pool::PooledTask, space_names::SpaceName};
use tokio::time::Instant;

/// How long a bid holds room here, whatever becomes of its call to the hub.
/// Longer than the hub's window, so a timely answer still finds the room.
pub(super) const HOLD: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BidTask {
    pub number: SpaceNumber,
    pub name: SpaceName,
    /// The CI job's name, none for an agent's start.
    pub job: Option<String>,
}

impl BidTask {
    fn of(task: &PooledTask) -> Self {
        Self {
            number: task.number,
            name: task.name.clone(),
            job: task.job().map(|job| job.job.name.clone()),
        }
    }
}

struct Hold {
    until: Instant,
    task: BidTask,
}

#[derive(Default)]
pub(crate) struct Holds(Mutex<HashMap<BidId, Hold>>);

impl Holds {
    pub(super) fn begin(&self, bid: &BidId, task: &PooledTask) {
        let hold = Hold {
            until: Instant::now() + HOLD,
            task: BidTask::of(task),
        };
        self.0.lock().unwrap().insert(bid.clone(), hold);
    }

    /// When the hold of `bid` ends; none for a bid of an earlier run.
    pub(super) fn until(&self, bid: &BidId) -> Option<Instant> {
        self.0.lock().unwrap().get(bid).map(|hold| hold.until)
    }

    /// Which bids still hold room when a grant arrives. The store checks
    /// the bid ID and step again in the transaction that takes the grant.
    pub(super) fn live(&self) -> HashSet<BidId> {
        let holds = self.0.lock().unwrap();
        let now = Instant::now();
        holds
            .iter()
            .filter(|(_, hold)| hold.until > now)
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub(super) fn task(&self, bid: &BidId) -> Option<BidTask> {
        (self.0.lock().unwrap().get(bid)).map(|hold| hold.task.clone())
    }

    pub(super) fn end(&self, bid: &BidId) {
        self.0.lock().unwrap().remove(bid);
    }

    pub(super) fn keep(&self, bidding: &HashSet<BidId>) {
        let now = Instant::now();
        (self.0.lock().unwrap()).retain(|bid, hold| hold.until > now || bidding.contains(bid));
    }
}

/// The tasks this machine won after their bids' room was given up, which
/// admission ranks again beside the hub's offers.
#[derive(Default)]
pub(crate) struct LateWins(Mutex<HashMap<SpaceId, PooledTask>>);

impl LateWins {
    pub(super) fn add(&self, task: &PooledTask) {
        (self.0.lock().unwrap()).insert(task.space.clone(), task.clone());
    }

    pub(super) fn get(&self, space: &SpaceId) -> Option<PooledTask> {
        self.0.lock().unwrap().get(space).cloned()
    }

    pub(super) fn all(&self) -> Vec<PooledTask> {
        self.0.lock().unwrap().values().cloned().collect()
    }

    pub(super) fn take(&self, space: &SpaceId) {
        self.0.lock().unwrap().remove(space);
    }
}
