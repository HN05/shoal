//! The reviews' records: the spaces whose agent a test gives a pending
//! review.
use shoal_ids::space_ids::SpaceId;
use shoal_store::State;

use super::Recorded;
use crate::daemon::ReviewRecords;

impl ReviewRecords for Recorded {
    fn continue_message(&self, _: &State, id: &SpaceId) -> Option<String> {
        self.pending_reviews.lock().unwrap().get(id).cloned()
    }
}
