//! An agent queue that admits every run at once.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::daemon::{Admission, Queue};

impl Queue for Recorded {
    fn admit<'a>(
        &'a self,
        _repository: &'a RepositoryId,
        _space: &'a SpaceId,
        _after_stop: bool,
        _stop: Box<dyn FnOnce() + Send + Sync>,
    ) -> BoxFuture<'a, Result<Box<dyn Admission + 'a>>> {
        Box::pin(async { Ok(Box::new(Admitted) as Box<dyn Admission>) })
    }

    fn hold_admission(&self, _repository: &RepositoryId) {}
}

/// An admission granted at once.
struct Admitted;

impl Admission for Admitted {
    fn admitted(&mut self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }

    fn keep(self: Box<Self>) {}
}
