use anyhow::Result;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_store::State;

use super::{
    blockers,
    store::{self, Entry, record},
};
use crate::{Agents, daemon::Records};

pub(super) struct Reservation<'a> {
    pub entry: Entry<'a>,
    pub space: &'a SpaceId,
    launch_blocked: bool,
    space_blocked: bool,
}

impl Reservation<'_> {
    pub fn blocked(&self) -> bool {
        self.launch_blocked || self.space_blocked
    }

    fn release(&self) -> Option<QueueEntryId> {
        self.blocked().then(|| self.entry.id().clone())
    }
}

pub(super) fn immediate_launches<'a>(
    state: &'a State,
    records: &dyn Records,
) -> impl Iterator<Item = Reservation<'a>> {
    store::waiting_launches(state)
        .filter(|(entry, _)| entry.queued.entry().starts_at_once)
        .map(move |(entry, space)| Reservation {
            launch_blocked: blockers::records::held(state, entry.id()),
            space_blocked: blockers::space_blocked(records, state, space),
            entry,
            space,
        })
}

impl Agents {
    /// Once a dependency holds a launch, clearing it cannot restore the reservation.
    pub async fn release_blocked_reservations(&self) -> Result<()> {
        let records = self.records.clone();
        self.store
            .write(move |tx| {
                let blocked = immediate_launches(&tx.state(), &*records)
                    .filter_map(|reservation| reservation.release())
                    .collect::<Vec<_>>();
                for id in blocked {
                    record::update(tx, &id, |entry| entry.starts_at_once = false)?;
                }
                Ok(())
            })
            .await
    }
}
