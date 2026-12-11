//! The usage of agents' sessions, which the tests of spaces leave
//! unrecorded.
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;

use crate::daemon::Usage;

/// Usage that records nothing.
pub(crate) struct Unrecorded;

impl Usage for Unrecorded {
    fn record_before_removal<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}
