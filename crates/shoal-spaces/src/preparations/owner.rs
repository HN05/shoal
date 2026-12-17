use std::sync::Arc;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::operations::supervision::{Binding, Owner, Recovery};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Write, operations::OperationId};

use super::decide::Ending;
use super::operation::{self, Recovered};
use crate::{daemon::Daemon, log, model::QueueEntry};

/// The preparation `id` of `workspace` as the owner of its operation's
/// workers.
pub(super) struct PreparationOwner {
    pub(super) daemon: Arc<dyn Daemon>,
    pub(super) id: OperationId,
    pub(super) workspace: SpaceId,
}

impl PreparationOwner {
    /// Decide how the preparation goes on without the worker of `lost`. A
    /// queuing the lost worker finished ends the operation with the agent
    /// while it still waits in the queue.
    async fn recover_from(&self, lost: Binding) -> Result<Recovery> {
        let (daemon, spaces) = (&*self.daemon, self.daemon.spaces());
        let agent_taken = (spaces.workspace_agent_taken(daemon, &self.workspace)).await;
        let (id, binding) = (self.id, lost.clone());
        let recovered = (spaces.store)
            .write(move |tx| operation::recover(tx, id, &binding, agent_taken))
            .await?;
        let ending = match recovered {
            Recovered::Repeats => return Ok(Recovery::Resume),
            Recovered::Advanced => return Ok(Recovery::Advanced),
            Recovered::Ended(ending) => ending,
        };
        let queued = match ending {
            Ending::Prepared => self.waiting_agent().await,
            Ending::Failed(_) => None,
        };
        let ended = spaces.end_preparation(&self.workspace, &lost.worker, ending, queued);
        Ok(Recovery::Finish(ended.await))
    }
}

impl PreparationOwner {
    /// The queue entry of the workspace's agent while it waits there.
    async fn waiting_agent(&self) -> Option<QueueEntry> {
        let entry = self.daemon.agents().agent_queue_entry(&self.workspace);
        entry.await.unwrap_or_else(|error| {
            log!("the queued agent of {} not read: {error:#}", self.workspace);
            None
        })
    }
}

impl Owner for PreparationOwner {
    fn assign(&self, tx: &Write<'_>, previous: &Binding, next: &str) -> Result<()> {
        operation::replace(tx, self.id, previous, next)
    }

    fn recover(&self, lost: Binding, _cancelled: bool) -> BoxFuture<'_, Result<Recovery>> {
        // The preparation's record holds the cancel, which the daemon
        // records before it interrupts the worker.
        Box::pin(self.recover_from(lost))
    }
}
