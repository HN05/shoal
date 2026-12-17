use std::sync::Arc;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::{
    claims::ClaimId,
    operations::supervision::{Binding, Owner, Recovery},
};
use shoal_protocol::protocol::Body;
use shoal_store::{Write, operations::OperationId};

use super::{
    decide::Event,
    live::Live,
    operation::{self, Stepped},
};
use crate::{Links, daemon::Daemon};

/// What the registry asks of a PR opening as it replaces the opening's
/// lost workers.
pub(super) struct PullOpeningOwner {
    links: Arc<Links>,
    daemon: Arc<dyn Daemon>,
    id: OperationId,
    live: Arc<Live>,
}

impl PullOpeningOwner {
    pub fn register(
        links: &Arc<Links>,
        daemon: Arc<dyn Daemon>,
        id: OperationId,
        claim: ClaimId,
    ) -> Arc<Self> {
        let live = links.pull_openings.start(id, Live::of(claim));
        Arc::new(Self {
            links: links.clone(),
            daemon,
            id,
            live,
        })
    }

    async fn lost(&self, lost: Binding) -> Result<Recovery> {
        let id = self.id;
        let opened = self.live.opened.get().cloned();
        let (_, stepped) = (self.links.store)
            .write(move |tx| {
                let opened = opened.as_ref();
                operation::step(tx, id, &lost, &Event::Lost { opened })
            })
            .await?;
        Ok(match stepped {
            Stepped::Ended { record, ending } => {
                Recovery::Finish(super::finish::ended(&*self.daemon, &record, ending).await)
            }
            Stepped::Next(_) => Recovery::Resume,
        })
    }
}

impl Owner for PullOpeningOwner {
    fn assign(&self, tx: &Write<'_>, previous: &Binding, next: &str) -> Result<()> {
        operation::replace(tx, self.id, previous, next)
    }

    fn answered(&self, body: &Body) {
        self.live.answered(body);
    }

    fn recover(&self, lost: Binding, _cancelled: bool) -> BoxFuture<'_, Result<Recovery>> {
        // The daemon records a cancel before it interrupts the worker.
        Box::pin(self.lost(lost))
    }
}

impl Drop for PullOpeningOwner {
    fn drop(&mut self) {
        self.links.pull_openings.finish(self.id);
    }
}

#[cfg(test)]
mod tests;
