//! The other machines' spaces: those a test names have a space below them
//! that works on another machine.
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::daemon::Elsewhere;

impl Elsewhere for Recorded {
    fn works_below_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool> {
        let works = self.working_elsewhere.lock().unwrap().contains(id);
        Box::pin(async move { works })
    }
}
