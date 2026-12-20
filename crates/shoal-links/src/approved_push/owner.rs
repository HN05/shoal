use std::sync::Arc;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::{
    claims::ClaimId,
    operations::supervision::{Binding, Owner, Recovery},
};
use shoal_store::{Write, operations::OperationId};

use super::{decide::Event, operation};
use crate::Links;

/// Leaves every recovery to the next worker, whose first report the daemon
/// answers from the recorded state.
pub(super) struct ApprovedPushOwner {
    links: Arc<Links>,
    id: OperationId,
}

impl ApprovedPushOwner {
    pub fn register(links: &Arc<Links>, id: OperationId, claim: ClaimId) -> Arc<Self> {
        links.approved_pushes.start(id, claim);
        Arc::new(Self {
            links: links.clone(),
            id,
        })
    }

    async fn lost(&self, lost: Binding) -> Result<Recovery> {
        let (id, records) = (self.id, self.links.records.clone());
        (self.links.store)
            .write(move |tx| operation::step(tx, records.approvals(), id, &lost, &Event::Lost))
            .await?;
        Ok(Recovery::Resume)
    }
}

impl Owner for ApprovedPushOwner {
    fn assign(&self, tx: &Write<'_>, previous: &Binding, next: &str) -> Result<()> {
        operation::replace(tx, self.id, previous, next)
    }

    fn recover(&self, lost: Binding, _cancelled: bool) -> BoxFuture<'_, Result<Recovery>> {
        Box::pin(self.lost(lost))
    }
}

impl Drop for ApprovedPushOwner {
    fn drop(&mut self) {
        self.links.approved_pushes.finish(self.id);
    }
}
