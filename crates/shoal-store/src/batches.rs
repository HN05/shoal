use std::sync::Arc;

use tokio::sync::broadcast;

use shoal_protocol::subscriptions::changes::Affected;

use crate::Key;
use crate::log::Sequence;
use crate::state::State;

/// How many batches a consumer may fall behind before it misses some and
/// must compare everything it derived with the state instead.
const KEPT: usize = 512;

#[derive(Debug)]
pub struct Batch {
    pub state: Arc<State>,
    pub changed: Vec<(&'static str, Key)>,
}

impl Batch {
    pub fn sequence(&self) -> Sequence {
        self.state.sequence()
    }
}

pub(crate) struct Batches(broadcast::Sender<Arc<Batch>>);

impl Batches {
    pub fn new() -> Self {
        Self(broadcast::channel(KEPT).0)
    }

    pub fn publish(&self, batch: Arc<Batch>) {
        let _ = self.0.send(batch);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Batch>> {
        self.0.subscribe()
    }
}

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
