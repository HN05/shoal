use std::sync::Arc;

use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use shoal_daemon_base::{
    claims::ClaimId,
    operations::supervision::{Binding, Owner, Recovery},
};
use shoal_protocol::protocol::Body;
use shoal_store::{Write, operations::OperationId};

use super::{
    decide::{Event, Next},
    live::Live,
    operation::{self, Stepped},
    resume::created_workspace,
};
use crate::{Links, daemon::Daemon};

pub(super) struct RevertOwner {
    links: Arc<Links>,
    daemon: Arc<dyn Daemon>,
    id: OperationId,
    live: Arc<Live>,
}

impl RevertOwner {
    pub fn register(
        links: &Arc<Links>,
        daemon: Arc<dyn Daemon>,
        id: OperationId,
        claim: ClaimId,
    ) -> Arc<Self> {
        let live = links.reverts.start(id, Live::of(claim));
        Arc::new(Self {
            links: links.clone(),
            daemon,
            id,
            live,
        })
    }

    async fn lost(&self, lost: Binding) -> Result<Recovery> {
        let id = self.id;
        let revert = operation::recorded(&self.links.store.state(), id)?
            .with_context(|| format!("no revert {id} runs"))?;
        let created = created_workspace(&*self.daemon, &revert).await?;
        let opened = self.live.opened.get().cloned();
        let (decision, stepped) = self
            .links
            .store
            .write(move |tx| {
                let event = Event::Lost {
                    created: created.as_ref(),
                    opened: opened.as_ref(),
                };
                operation::step(tx, id, &lost, &event)
            })
            .await?;
        Ok(match stepped {
            Stepped::Ended { record, ending } => {
                Recovery::Finish(super::finish::ended(&*self.daemon, &record, ending, None).await)
            }
            Stepped::Next(_) if matches!(decision.next, Next::Move(_)) => Recovery::Advanced,
            Stepped::Next(_) => Recovery::Resume,
        })
    }
}

impl Owner for RevertOwner {
    fn assign(&self, tx: &Write<'_>, previous: &Binding, next: &str) -> Result<()> {
        operation::replace(tx, self.id, previous, next)
    }

    fn answered(&self, body: &Body) {
        self.live.answered(body);
    }

    fn recover(&self, lost: Binding, _cancelled: bool) -> BoxFuture<'_, Result<Recovery>> {
        // The daemon records cancellation before interrupting the worker.
        Box::pin(self.lost(lost))
    }
}

impl Drop for RevertOwner {
    fn drop(&mut self) {
        self.links.reverts.finish(self.id);
    }
}
