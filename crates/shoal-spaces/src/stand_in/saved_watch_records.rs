use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;
use shoal_protocol::transfer::PackedWatches;
use shoal_store::{State, Write};

use crate::daemon::SavedWatchRecords;

pub(crate) struct Unwatched;

impl SavedWatchRecords for Unwatched {
    fn suspend_watches(&self, _: &Write<'_>, _: &SpaceId, _: UnixTime) {}

    fn keep_watches(&self, _: &Write<'_>, _: &SpaceId, _: UnixTime) {}

    fn reopen_watches(&self, _: &Write<'_>, _: &SpaceId) {}

    fn restore_watches(&self, _: &Write<'_>, _: &SpaceId) {}

    fn pack_watches(&self, _: &State, _: &SpaceId, _: UnixTime) -> Result<Option<PackedWatches>> {
        Ok(None)
    }

    fn unpack_watches(
        &self,
        _: &Write<'_>,
        _: &SpaceId,
        _: PackedWatches,
        _: UnixTime,
    ) -> Result<()> {
        Ok(())
    }

    fn watch_state(&self, _: &State, _: &SpaceId) -> serde_json::Value {
        serde_json::Value::Null
    }
}
