use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard},
};

use shoal_ids::{move_tickets::MoveTicket, space_ids::SpaceId};
use shoal_protocol::{hub::packages::Departure, model::TakenOver};

pub(crate) type Moves = Arrivals<MoveTicket, String, ()>;

/// Keyed by the package's own space, whose import also claims the spaces the
/// package carries.
pub(crate) type Takeovers = Arrivals<SpaceId, Departed, TakenOver>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Departed {
    pub machine: String,
    pub departure: Departure,
}

/// The hub can ask for a takeover again while its import runs, so imports with
/// the same key overlap, and each ends only its own entry.
pub(crate) struct Arrivals<Key, Source, Claimed>(Mutex<Running<Key, Source, Claimed>>);

struct Running<Key, Source, Claimed> {
    started: u64,
    imports: Vec<Import<Key, Source, Claimed>>,
}

struct Import<Key, Source, Claimed> {
    number: u64,
    key: Key,
    source: Source,
    claimed: HashMap<SpaceId, Claimed>,
}

impl<Key, Source, Claimed> Default for Arrivals<Key, Source, Claimed> {
    fn default() -> Self {
        Self(Mutex::new(Running {
            started: 0,
            imports: Vec::new(),
        }))
    }
}

impl<Key, Source, Claimed> Arrivals<Key, Source, Claimed> {
    fn running(&self) -> MutexGuard<'_, Running<Key, Source, Claimed>> {
        self.0.lock().unwrap()
    }
}

impl<Key: Clone + PartialEq, Source: Clone, Claimed: Clone> Arrivals<Key, Source, Claimed> {
    pub(crate) fn expect(&self, key: &Key, source: Source) -> Expected<'_, Key, Source, Claimed> {
        let mut running = self.running();
        running.started += 1;
        let number = running.started;
        running.imports.push(Import {
            number,
            key: key.clone(),
            source,
            claimed: HashMap::new(),
        });
        Expected {
            arrivals: self,
            number,
        }
    }

    pub(crate) fn claimed(&self, key: &Key, id: &SpaceId, claimed: &Claimed) {
        let mut running = self.running();
        for import in running
            .imports
            .iter_mut()
            .filter(|import| import.key == *key)
        {
            import.claimed.insert(id.clone(), claimed.clone());
        }
    }

    pub(crate) fn opened(&self, id: &SpaceId) -> Option<(Source, Claimed)> {
        let mut opened = None;
        for import in &mut self.running().imports {
            if let Some(claimed) = import.claimed.remove(id) {
                opened = Some((import.source.clone(), claimed));
            }
        }
        opened
    }
}

pub(crate) struct Expected<'a, Key, Source, Claimed> {
    arrivals: &'a Arrivals<Key, Source, Claimed>,
    number: u64,
}

impl<Key, Source, Claimed> Drop for Expected<'_, Key, Source, Claimed> {
    fn drop(&mut self) {
        let mut running = self.arrivals.running();
        running
            .imports
            .retain(|import| import.number != self.number);
    }
}

#[cfg(test)]
mod tests;
