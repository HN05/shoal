use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::links::Updates;

use crate::{
    agent_hooks::delivery::{self, Inbox},
    client::connection::CommandPaths,
    execution::wake,
    model::ExecutionSpace,
};

pub(super) struct Delivery {
    pub(super) prompt: String,
    pub(super) acknowledge: BoxFuture<'static, ()>,
}

pub(super) trait Source: Send + Sync {
    fn await_due(&self) -> BoxFuture<'_, ()>;

    /// None when none wait, or when a stop of the agent came first, which
    /// leaves them for its restore.
    fn take(&self) -> BoxFuture<'_, Option<Delivery>>;
}

pub(super) struct FromDaemon {
    paths: CommandPaths,
    space: SpaceId,
    inbox: Inbox,
}

impl FromDaemon {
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

    async fn read_updates(&self) -> Updates {
        let mut reports = wake::FailureReports::default();
        loop {
            match self.inbox.updates(&self.paths).await {
                Ok(updates) => return updates,
                Err(error) => {
                    let error = error.context("cannot read the agent's updates");
                    eprintln!("shoal: {error:#}");
                    reports.report(&self.paths, &self.space, &error).await;
                    tokio::time::sleep(wake::RETRY_INTERVAL).await;
                }
            }
        }
    }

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
        Box::pin(wake::await_wake(paths, space, true, None))
    }

    fn take(&self) -> BoxFuture<'_, Option<Delivery>> {
        Box::pin(self.take_updates())
    }
}

#[cfg(test)]
mod tests;
