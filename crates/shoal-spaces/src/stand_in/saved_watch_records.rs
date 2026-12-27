use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;
use shoal_store::Write;

use crate::daemon::SavedWatchRecords;

pub(crate) struct Unwatched;

impl SavedWatchRecords for Unwatched {
    fn suspend_watches(&self, _: &Write<'_>, _: &SpaceId, _: UnixTime) {}
}
