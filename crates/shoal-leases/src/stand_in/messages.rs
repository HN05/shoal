//! What the agents were told, which the fixture records.
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::daemon::Messages;

impl Messages for Recorded {
    fn tell_agent<'a>(&'a self, id: &'a SpaceId, message: String) -> BoxFuture<'a, ()> {
        self.told.lock().unwrap().push((id.clone(), message));
        Box::pin(async {})
    }
}
