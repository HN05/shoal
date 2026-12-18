use std::collections::HashMap;

use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::queue::holds::held_by_label;

use super::AgentQueue;
use crate::model::{EntryWait, HeldBy};

#[derive(Default)]
pub(super) struct EntryWaits {
    waits: HashMap<QueueEntryId, EntryWait>,
    updated: HashMap<QueueEntryId, SpaceId>,
}

impl EntryWaits {
    fn held(&self, id: &QueueEntryId) -> Option<&HeldBy> {
        match self.waits.get(id)? {
            EntryWait::Held { held_by, .. } => Some(held_by),
            _ => None,
        }
    }

    fn update_hold(&self, id: &QueueEntryId) -> Option<&HeldBy> {
        self.updated.get(id)?;
        self.held(id)
    }

    /// These waits, with what `previous` saw for each of the `kept_out`
    /// entries, which this pass left out, so a held entry stays listed as
    /// held while its caller keeps it.
    fn keeping(mut self, previous: &Self, kept_out: &[QueueEntryId]) -> Self {
        for id in kept_out {
            if let Some(seen) = previous.waits.get(id) {
                self.waits.insert(id.clone(), seen.clone());
            }
        }
        self
    }

    fn changes(&self, previous: &Self) -> Vec<(SpaceId, HeldBy)> {
        self.updated
            .iter()
            .filter_map(|(id, space)| {
                let held = self.held(id)?;
                let changed = previous
                    .update_hold(id)
                    .is_none_or(|before| !same_reason(before, held));
                changed.then(|| (space.clone(), held.clone()))
            })
            .collect()
    }
}

fn same_reason(before: &HeldBy, now: &HeldBy) -> bool {
    match (before, now) {
        (HeldBy::Reading { reading: a }, HeldBy::Reading { reading: b }) => a == b,
        (HeldBy::UpstreamLimit { limit: a, .. }, HeldBy::UpstreamLimit { limit: b, .. }) => a == b,
        _ => std::mem::discriminant(before) == std::mem::discriminant(now),
    }
}

impl AgentQueue {
    pub(in crate::queue) fn record_entry_waits(
        &self,
        waits: HashMap<QueueEntryId, EntryWait>,
        updated: HashMap<QueueEntryId, SpaceId>,
        kept_out: &[QueueEntryId],
    ) {
        let changes = {
            let mut previous = self.entry_waits.lock().unwrap();
            let next = EntryWaits { waits, updated }.keeping(&previous, kept_out);
            let changes = next.changes(&previous);
            *previous = next;
            changes
        };
        for (space, held) in changes {
            crate::log!(
                "Restore of space {space} held back after an update by {}",
                held_by_label(&held)
            );
        }
    }

    pub fn forget_entry_waits(&self) {
        *self.entry_waits.lock().unwrap() = EntryWaits::default();
    }

    pub fn entry_wait(&self, id: &QueueEntryId) -> Option<EntryWait> {
        self.entry_waits.lock().unwrap().waits.get(id).cloned()
    }

    pub fn held_for_memory(&self) -> usize {
        crate::queue::entry_waits::held_for_memory(self.entry_waits.lock().unwrap().waits.values())
    }

    pub fn held_back(&self, id: &QueueEntryId) -> Option<HeldBy> {
        self.entry_waits.lock().unwrap().held(id).cloned()
    }

    pub(in crate::queue) fn update_hold(&self, id: &QueueEntryId) -> Option<HeldBy> {
        self.entry_waits.lock().unwrap().update_hold(id).cloned()
    }
}

#[cfg(test)]
mod tests;
