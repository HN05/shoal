use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use shoal_store::operations::OperationId;

/// What the daemon keeps in memory, as `L`, of each operation of one kind
/// that a worker of this run carries out.
pub(crate) struct Active<L>(Mutex<HashMap<OperationId, Arc<L>>>);

impl<L> Default for Active<L> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<L> Active<L> {
    pub(crate) fn start(&self, id: OperationId, live: L) -> Arc<L> {
        let live = Arc::new(live);
        self.lock().insert(id, live.clone());
        live
    }

    pub(crate) fn finish(&self, id: OperationId) {
        self.lock().remove(&id);
    }

    pub(crate) fn get(&self, id: OperationId) -> Option<Arc<L>> {
        self.lock().get(&id).cloned()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<OperationId, Arc<L>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
