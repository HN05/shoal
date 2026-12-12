//! The batches the store publishes: each commit's changed records with the
//! state it left, which a consumer that keeps something derived from the
//! records, such as the daemon's view, applies in order.
use std::sync::Arc;

use tokio::sync::broadcast;

use shoal_protocol::subscriptions::changes::Affected;

use crate::Key;
use crate::log::Sequence;
use crate::state::State;

/// How many batches a consumer may fall behind before it misses some and
/// must compare everything it derived with the state instead.
const KEPT: usize = 512;

/// The records one commit changed, with the state it left.
#[derive(Debug)]
pub struct Batch {
    pub state: Arc<State>,
    /// Each record the commit put or removed, by its kind's name and key.
    pub changed: Vec<(&'static str, Key)>,
}

impl Batch {
    /// The log's last entry the commit appended.
    pub fn sequence(&self) -> Sequence {
        self.state.sequence()
    }
}

/// The sender of every batch the store publishes.
pub(crate) struct Batches(broadcast::Sender<Arc<Batch>>);

impl Batches {
    pub fn new() -> Self {
        Self(broadcast::channel(KEPT).0)
    }

    /// Publish `batch` to every consumer, none of which may have
    /// subscribed yet.
    pub fn publish(&self, batch: Batch) {
        let _ = self.0.send(Arc::new(batch));
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Batch>> {
        self.0.subscribe()
    }
}

/// What the change of the record `key` of `kind` from `before` to `after`
/// affects among the protocol records: what its old record and its new one
/// each affect.
pub fn affected(before: &State, after: &State, kind: &str, key: &Key) -> Vec<Affected> {
    let mut affected = Vec::new();
    for state in [before, after] {
        let Some(records) = state.kind(kind) else {
            continue;
        };
        if let Some(record) = records.get(key) {
            affected.extend(records.info.affects(state, record));
        }
    }
    affected.sort();
    affected.dedup();
    affected
}
