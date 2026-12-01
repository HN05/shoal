//! An agent queue that admits a run at once, or one protection stopped, or
//! every run while it holds them, once load recovered.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use tokio::sync::watch;

use super::Recorded;
use crate::daemon::{Admission, Queue};

impl Queue for Recorded {
    fn admit<'a>(
        &'a self,
        _repository: &'a RepositoryId,
        _space: &'a SpaceId,
        after_stop: bool,
        stop: Box<dyn FnOnce() + Send + Sync>,
    ) -> BoxFuture<'a, Result<Box<dyn Admission + 'a>>> {
        self.stops.lock().unwrap().push(stop);
        self.admissions
            .send_modify(|admissions| admissions.push(after_stop));
        let holding = self.holding.load(std::sync::atomic::Ordering::SeqCst);
        let waits = (after_stop || holding).then(|| self.recovered.subscribe());
        Box::pin(async { Ok(Box::new(Admitted(waits)) as Box<dyn Admission>) })
    }

    fn hold_admission(&self, repository: &RepositoryId) {
        self.held.lock().unwrap().push(repository.clone());
    }
}

/// An admission granted at once, or once load recovered.
struct Admitted(Option<watch::Receiver<bool>>);

impl Admission for Admitted {
    fn admitted(&mut self) -> BoxFuture<'_, ()> {
        Box::pin(async {
            if let Some(recovered) = &mut self.0 {
                let _ = recovered.wait_for(|recovered| *recovered).await;
            }
        })
    }

    fn keep(self: Box<Self>) {}
}
