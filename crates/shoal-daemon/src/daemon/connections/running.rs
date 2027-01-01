use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

use tokio::time::Instant;

use crate::daemon::log::elapsed;

pub(super) struct Running {
    share: usize,
    requests: Mutex<Requests>,
}

#[derive(Default)]
struct Requests {
    next: u64,
    started: BTreeMap<u64, (String, Instant)>,
    full: BTreeSet<String>,
}

pub(super) struct AtShare {
    pub first: bool,
}

pub(super) struct Entry {
    running: Arc<Running>,
    id: u64,
}

impl Running {
    pub(super) fn new(share: usize) -> Self {
        Self {
            share,
            requests: Mutex::default(),
        }
    }

    pub(super) fn share(&self) -> usize {
        self.share
    }

    pub(super) fn start(self: &Arc<Self>, method: String) -> Result<Entry, AtShare> {
        let mut requests = self.lock();
        let held = (requests.started.values())
            .filter(|(running, _)| *running == method)
            .count();
        if held >= self.share {
            let first = requests.full.insert(method);
            return Err(AtShare { first });
        }
        requests.full.remove(&method);
        let id = requests.next;
        requests.next += 1;
        requests.started.insert(id, (method, Instant::now()));
        Ok(Entry {
            running: self.clone(),
            id,
        })
    }

    pub(super) fn summary(&self) -> String {
        let now = Instant::now();
        let mut methods = BTreeMap::<&str, (usize, Instant)>::new();
        let requests = self.lock();
        for (method, started) in requests.started.values() {
            let (count, oldest) = methods.entry(method).or_insert((0, *started));
            *count += 1;
            *oldest = (*oldest).min(*started);
        }
        let mut methods = methods.into_iter().collect::<Vec<_>>();
        methods.sort_by_key(|(_, (count, oldest))| (std::cmp::Reverse(*count), *oldest));
        methods
            .into_iter()
            .map(|(method, (count, oldest))| {
                format!("{count} {method} (oldest {})", elapsed(now - oldest))
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Requests> {
        self.requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        self.running.lock().started.remove(&self.id);
    }
}

#[cfg(test)]
mod tests;
