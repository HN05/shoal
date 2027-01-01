use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
};

pub(super) struct Keyed<L>(Mutex<HashMap<String, Weak<L>>>);

impl<L> Default for Keyed<L> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<L: Default> Keyed<L> {
    pub(super) fn gate(&self, key: &str) -> Arc<L> {
        let mut gates = self.live();
        share(&mut gates, key.to_owned())
    }

    fn live(&self) -> std::sync::MutexGuard<'_, HashMap<String, Weak<L>>> {
        let mut gates = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        gates.retain(|_, gate| gate.strong_count() > 0);
        gates
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.live().len()
    }
}

fn share<L: Default>(gates: &mut HashMap<String, Weak<L>>, key: String) -> Arc<L> {
    let entry = gates.entry(key).or_default();
    entry.upgrade().unwrap_or_else(|| {
        let gate = Arc::default();
        *entry = Arc::downgrade(&gate);
        gate
    })
}
