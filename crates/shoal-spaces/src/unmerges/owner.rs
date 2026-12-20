use std::sync::Arc;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::operations::supervision::{Binding, Owner, Recovery};
use shoal_protocol::protocol::operations::{Ended, Failure};
use shoal_store::{Write, operations::OperationId};

use super::decide::{Event, Next};
use super::operation::{self, Applied};
use crate::daemon::Daemon;

/// The unmerge `id` as the owner of its operation's workers.
pub(super) struct UnmergeOwner {
    pub(super) daemon: Arc<dyn Daemon>,
    pub(super) id: OperationId,
}

impl UnmergeOwner {
    /// Decide how the unmerge goes on without the worker of `lost`, from
    /// where the default branch stands now.
    async fn recover_from(&self, lost: Binding) -> Result<Recovery> {
        let (daemon, spaces, id) = (&*self.daemon, self.daemon.spaces(), self.id);
        let Some(unmerging) = operation::recorded(&spaces.store.state(), id)? else {
            let message = format!("unmerge {id} ended without its worker");
            return Ok(Recovery::Finish(Ended::Failed(Failure::Failed { message })));
        };
        let default = spaces.unmerge_default_commit(daemon, &unmerging).await?;
        let (decision, applied) = (spaces.store)
            .write(move |tx| {
                let event = Event::Lost {
                    default: default.as_ref(),
                };
                operation::step(tx, id, &lost, &event)
            })
            .await?;
        Ok(match applied {
            Applied::Ended {
                record,
                workspace,
                ending,
            } => Recovery::Finish(spaces.end_unmerge(daemon, workspace, &record, ending).await),
            Applied::Stands(_) if matches!(decision.next, Next::Move(_)) => Recovery::Advanced,
            Applied::Stands(_) => Recovery::Resume,
        })
    }
}

impl Owner for UnmergeOwner {
    fn assign(&self, tx: &Write<'_>, previous: &Binding, next: &str) -> Result<()> {
        operation::replace(tx, self.id, previous, next)
    }

    fn recover(&self, lost: Binding, _cancelled: bool) -> BoxFuture<'_, Result<Recovery>> {
        // The unmerge's record holds the cancel, which the daemon records
        // before it interrupts the worker.
        Box::pin(self.recover_from(lost))
    }
}
