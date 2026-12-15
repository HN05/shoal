use anyhow::Result;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_store::State;

use super::{
    blockers,
    store::{self, Entry, record},
};
use crate::{Agents, daemon::Records};

pub(super) fn immediate_launches(state: &State) -> impl Iterator<Item = (Entry<'_>, &SpaceId)> {
    store::waiting_launches(state).filter(|(entry, _)| entry.queued.entry().starts_at_once)
}

pub(super) fn has_dependency(
    state: &State,
    records: &dyn Records,
    entry: &QueueEntryId,
    space: &SpaceId,
) -> bool {
    blockers::records::held(state, entry) || blockers::space_blocked(records, state, space)
}

impl Agents {
    /// Run before requests on restart or under the admission gate. Once a
    /// dependency holds a launch, clearing it cannot restore the reservation.
    pub async fn release_blocked_reservations(&self) -> Result<()> {
        let state = self.store.state();
        let blocked = immediate_launches(&state)
            .filter(|(entry, space)| has_dependency(&state, &*self.records, entry.id(), space))
            .map(|(entry, _)| entry.id().clone())
            .collect::<Vec<_>>();
        if blocked.is_empty() {
            return Ok(());
        }
        self.store
            .write(move |tx| {
                for id in blocked {
                    record::update(tx, &id, |entry| entry.starts_at_once = false)?;
                }
                Ok(())
            })
            .await
    }
}
