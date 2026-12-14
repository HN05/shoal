use std::collections::HashMap;

use super::{Daemon, EntryWait, HeldBy, QueueEntryId, SpaceId, WaitingWork, Wake};
use crate::queue::{
    store::QueuedRow,
    waits::WaitReason,
    wake::{Stopped, stopped_in},
};
use shoal_store::State;

#[derive(Default)]
pub(super) struct Updates {
    waiting: HashMap<QueueEntryId, SpaceId>,
    skipped: HashMap<QueueEntryId, HeldBy>,
}

impl Updates {
    pub(super) fn waiting(state: &State, queued: &[QueuedRow]) -> Self {
        let waiting = queued
            .iter()
            .filter_map(|row| {
                let execution = row.execution.as_ref()?;
                if !row.automatic || stopped_in(state, execution) != Stopped::BetweenTurns {
                    return None;
                }
                Some((row.id.clone(), row.workspace.clone()?))
            })
            .collect();
        Self {
            waiting,
            ..Self::default()
        }
    }

    pub(super) fn skipped(&mut self, id: &QueueEntryId, held: HeldBy) {
        if self.waiting.contains_key(id) {
            self.skipped.insert(id.clone(), held);
        }
    }
}

impl WaitingWork {
    pub(super) async fn held_updates(
        &self,
        daemon: &dyn Daemon,
        waits: &mut HashMap<QueueEntryId, EntryWait>,
        reasons: &mut HashMap<QueueEntryId, WaitReason>,
    ) -> HashMap<QueueEntryId, SpaceId> {
        let mut updated = HashMap::new();
        for (id, space) in &self.updates.waiting {
            let Some(wait) = waits.get_mut(id) else {
                continue;
            };
            let skipped = self.updates.skipped.get(id);
            if skipped.is_none() && !matches!(wait, EntryWait::Held { .. }) {
                continue;
            }
            if !self.update_recorded(daemon, id, space).await {
                continue;
            }
            if let Some(held) = skipped {
                reasons.insert(id.clone(), WaitReason::of(held));
                *wait = EntryWait::Held {
                    held_by: held.clone(),
                    machine: None,
                };
            }
            updated.insert(id.clone(), space.clone());
        }
        updated
    }

    async fn update_recorded(
        &self,
        daemon: &dyn Daemon,
        id: &QueueEntryId,
        space: &SpaceId,
    ) -> bool {
        if self.restores.get(id).is_some_and(|restore| {
            matches!(
                restore.wake,
                Wake::Update { due: true } | Wake::Merge | Wake::Recovery { keeps_slot: false }
            )
        }) {
            return true;
        }
        match daemon.links().agent_updates_recorded(space).await {
            Ok(recorded) => recorded,
            Err(error) => {
                crate::log!("Could not check for an update for {space}: {error:#}");
                false
            }
        }
    }
}
