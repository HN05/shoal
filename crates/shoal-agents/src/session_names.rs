use std::{sync::Arc, time::Duration};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::callers::Caller;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;
use shoal_terminal::SpaceNames;

use crate::{Agents, daemon::Daemon, log};

/// Shoal starts the server on demand, outside the daemon, so the follower polls
/// for it.
const SERVER_CHECK_INTERVAL: Duration = Duration::from_secs(30);

pub async fn run(agents: Arc<Agents>, daemon: Arc<dyn Daemon>) {
    if agents.operations.fakes() {
        return;
    }
    let names = Names {
        agents: &agents,
        daemon: &*daemon,
    };
    loop {
        let followed = shoal_terminal::follow_session_names(&agents.paths.state, &names);
        if let Err(error) = followed.await {
            log!("follow the Rex sessions' names: {error:#}");
        }
        tokio::time::sleep(SERVER_CHECK_INTERVAL).await;
    }
}

impl Agents {
    /// A failure leaves the old label, which the next follower connection
    /// replaces.
    pub async fn relabel_space_session(&self, id: &SpaceId, name: &SpaceName) {
        let relabelled = shoal_terminal::relabel_space_session(&self.paths.state, id, name);
        if let Err(error) = relabelled.await {
            log!("relabel the Rex session of space {id}: {error:#}");
        }
    }
}

struct Names<'a> {
    agents: &'a Agents,
    daemon: &'a dyn Daemon,
}

impl SpaceNames for Names<'_> {
    fn name<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<SpaceName>>> {
        Box::pin(async move {
            let space = self.daemon.spaces().find_space(id).await?;
            Ok(space.map(|space| space.name))
        })
    }

    fn rename<'a>(&'a self, id: &'a SpaceId, name: &'a SpaceName) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let previous = self.daemon.spaces().rename_space(id, name).await?;
            if let Some(previous) = previous {
                (self.agents)
                    .relabel_space_places(self.daemon, id, &previous, Caller::root())
                    .await;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests;
