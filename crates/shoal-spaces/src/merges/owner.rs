use std::sync::Arc;

use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use shoal_daemon_base::operations::supervision::{Binding, Owner, Recovery};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::protocol::operations::Ended;
use shoal_store::{Write, operations::OperationId};

use super::operation::{self, Recovered};
use crate::daemon::Daemon;

/// The merge `id` of `workspace` as the owner of its operation's workers.
pub(super) struct MergeOwner {
    pub(super) daemon: Arc<dyn Daemon>,
    pub(super) id: OperationId,
    pub(super) workspace: SpaceId,
}

impl MergeOwner {
    /// Decide how the merge goes on without the worker of `lost`, from what
    /// its repository shows of the step that worker left unreported.
    async fn recover_from(&self, lost: Binding) -> Result<Recovery> {
        let (daemon, spaces, id) = (&*self.daemon, self.daemon.spaces(), self.id);
        let merging = operation::recorded(&spaces.store.state(), id)?;
        let facts = match &merging {
            Some(merging) => spaces.merge_facts_or_unknown(merging).await,
            None => Default::default(),
        };
        let binding = lost.clone();
        let recovered = (spaces.store)
            .write(move |tx| operation::recover(tx, id, &binding, &facts))
            .await?;
        Ok(match recovered {
            Recovered::Repeats => Recovery::Resume,
            Recovered::Advanced => Recovery::Advanced,
            Recovered::Gone(failure) => Recovery::Finish(Ended::Failed(failure)),
            Recovered::Ended { record, ending } => {
                let ending = spaces.end_merge(daemon, &self.workspace, &record, ending);
                Recovery::Finish(ending.await)
            }
        })
    }
}

impl Owner for MergeOwner {
    fn assign(&self, tx: &Write<'_>, previous: &Binding, next: &str) -> Result<()> {
        operation::replace(tx, self.id, previous, next)
            .with_context(|| format!("merge {} takes no new worker", self.id))
    }

    fn recover(&self, lost: Binding, _cancelled: bool) -> BoxFuture<'_, Result<Recovery>> {
        // The merge's record holds the cancel, which the daemon records
        // before it interrupts the worker.
        Box::pin(self.recover_from(lost))
    }
}
