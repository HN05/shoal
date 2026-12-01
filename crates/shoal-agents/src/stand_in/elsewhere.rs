//! The other machines' spaces: those a test names have a space below them
//! that works on another machine, or spaces here below them through one.
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::daemon::Elsewhere;

impl Elsewhere for Recorded {
    fn works_below_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool> {
        let works = self.working_elsewhere.lock().unwrap().contains(id);
        Box::pin(async move { works })
    }

    fn reached_through_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        let reached = self.reached_elsewhere.lock().unwrap();
        let reached = reached.get(id).cloned().unwrap_or_default();
        Box::pin(async move { reached })
    }
}
