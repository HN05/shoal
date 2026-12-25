use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::item_numbers::ItemNumber;
use shoal_store::{Read, State};

use super::Recorded;
use crate::daemon::ThreadRecords;

impl ThreadRecords for Recorded {
    fn waits_for_holder(&self, _: &Read<'_>, id: &SpaceId) -> Result<bool> {
        Ok(self.waiting_threads.lock().unwrap().contains(id))
    }

    fn current_thread(&self, _: &State, id: &SpaceId) -> Option<ItemNumber> {
        self.current_threads.lock().unwrap().get(id).copied()
    }
}
