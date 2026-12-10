//! The space's updates that the wrapper sends an idle ACP agent as its next
//! prompt, read from the daemon as the hooks of other agents read them.
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::links::Updates;

use crate::{
    agent_hooks::delivery::{self, Inbox},
    client::connection::CommandPaths,
    model::ExecutionSpace,
};

/// Updates as the prompt that delivers them, and what marks them
/// delivered.
pub(super) struct Delivery {
    pub(super) prompt: String,
    pub(super) acknowledge: BoxFuture<'static, ()>,
}

/// Where the agent's updates come from.
pub(super) trait Source: Send + Sync {
    /// Return once the agent is idle with updates due.
    fn await_due(&self) -> BoxFuture<'_, ()>;

    /// The waiting updates, with the turn they start recorded; none when
    /// none wait, or when a stop of the agent came first, which leaves them
    /// for its restore.
    fn take(&self) -> BoxFuture<'_, Option<Delivery>>;
}

/// The updates the daemon holds for the agent of a space.
pub(super) struct FromDaemon {
    paths: CommandPaths,
    space: SpaceId,
    inbox: Inbox,
}

impl FromDaemon {
    /// The updates of the agent in `space`, read as `paths` say, in the
    /// agent's execution's scope.
    pub(super) fn new(paths: CommandPaths, space: &ExecutionSpace) -> Self {
        Self {
            paths,
            space: space.id.clone(),
            inbox: Inbox::of(space),
        }
    }

    async fn take_updates(&self) -> Option<Delivery> {
        let updates = self.read_updates().await;
        if updates.alerts.is_empty() && updates.updates.is_empty() {
            return None;
        }
        if !delivery::turn_starts(&self.paths, &self.inbox).await {
            return None;
        }
        Some(Delivery {
            prompt: self.inbox.hook_context(&updates),
            acknowledge: self.acknowledgement(updates),
        })
    }

    /// The updates that wait, read again after each failure.
    async fn read_updates(&self) -> Updates {
        loop {
            match self.inbox.updates(&self.paths).await {
                Ok(updates) => return updates,
                Err(error) => {
                    eprintln!("shoal: cannot read the agent's updates: {error:#}");
                    tokio::time::sleep(crate::execution::wake::RETRY_INTERVAL).await;
                }
            }
        }
    }

    /// What marks `updates` delivered, once run.
    fn acknowledgement(&self, updates: Updates) -> BoxFuture<'static, ()> {
        let (paths, inbox) = (self.paths.clone(), self.inbox.clone());
        Box::pin(async move {
            if let Err(error) = inbox.acknowledge(&paths, &updates).await {
                eprintln!("shoal: these updates may be delivered again: {error:#}");
            }
        })
    }
}

impl Source for FromDaemon {
    fn await_due(&self) -> BoxFuture<'_, ()> {
        let (paths, space) = (&self.paths, &self.space);
        Box::pin(crate::execution::wake::await_wake(paths, space, true, None))
    }

    fn take(&self) -> BoxFuture<'_, Option<Delivery>> {
        Box::pin(self.take_updates())
    }
}
