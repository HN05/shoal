//! The names of spaces and their sessions on Shoal's dedicated Rex server,
//! which [`shoal_terminal::follow_session_names`] keeps the same both ways
//! while the server holds sessions.
use std::{sync::Arc, time::Duration};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;
use shoal_terminal::SpaceNames;

use crate::{Agents, daemon::Daemon, log};

/// How long the follower waits before it looks for a server again: Shoal
/// starts the server on demand, outside the daemon.
const SERVER_CHECK_INTERVAL: Duration = Duration::from_secs(30);

/// Follow the dedicated server's session names whenever it runs. A test
/// daemon, whose terminal hosts are fakes, follows none.
pub async fn run(agents: Arc<Agents>, daemon: Arc<dyn Daemon>) {
    if agents.operations.fakes() {
        return;
    }
    let names = Names(&*daemon);
    loop {
        let followed = shoal_terminal::follow_session_names(&agents.paths.state, &names);
        if let Err(error) = followed.await {
            log!("follow the Rex sessions' names: {error:#}");
        }
        tokio::time::sleep(SERVER_CHECK_INTERVAL).await;
    }
}

impl Agents {
    /// Give the session of the space `id` its new `name` once a rename
    /// committed. A failure leaves the old label, which the next follower
    /// connection replaces.
    pub async fn relabel_space_session(&self, id: &SpaceId, name: &SpaceName) {
        let relabelled = shoal_terminal::relabel_space_session(&self.paths.state, id, name);
        if let Err(error) = relabelled.await {
            log!("relabel the Rex session of space {id}: {error:#}");
        }
    }
}

struct Names<'a>(&'a dyn Daemon);

impl SpaceNames for Names<'_> {
    fn name<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<SpaceName>>> {
        Box::pin(async move {
            let space = self.0.spaces().find_space(id).await?;
            Ok(space.map(|space| space.name))
        })
    }

    fn rename<'a>(&'a self, id: &'a SpaceId, name: &'a SpaceName) -> BoxFuture<'a, Result<()>> {
        self.0.spaces().rename_space(id, name)
    }
}
