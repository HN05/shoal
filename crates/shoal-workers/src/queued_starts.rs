//! The daemon's worker for an admitted agent queue entry.
mod launch;
mod ran;
mod restore;
pub(crate) mod status;

pub(crate) use status::launch_refusal;

use anyhow::Result;

use crate::client::queue;
use crate::{caller::Caller, client::connection::CommandPaths, state::QueueKind};
use shoal_ids::queue_entry_ids::QueueEntryId;

/// Start the admitted queue `entry`: open its launch's place, or restore its
/// stopped agent, freeing its slot with the error when that fails.
pub async fn run(caller: Caller<'_>, entry: QueueEntryId) -> Result<i32> {
    let paths = caller.paths;
    let started = start(caller, &entry).await;
    if let Err(error) = &started {
        fail(paths, &entry, error).await;
    }
    started.map(|()| 0)
}

async fn start(caller: Caller<'_>, entry: &QueueEntryId) -> Result<()> {
    let paths = caller.paths;
    let queued = queue::entries(paths)
        .await?
        .into_iter()
        .find(|queued| queued.id == *entry)
        .ok_or_else(|| anyhow::anyhow!("queue entry no longer exists"))?;
    match queued.kind {
        QueueKind::Launch => launch::start(caller, entry).await,
        QueueKind::Restore => restore::start(caller, &queued).await,
        QueueKind::Job => anyhow::bail!("the daemon starts a CI job itself"),
        QueueKind::Command => anyhow::bail!("a command's own wrapper starts it"),
        QueueKind::SeedBuild => anyhow::bail!("the daemon builds a seed itself"),
    }
}

/// Free a starting entry's slot after its launch failed; the daemon notifies
/// the user with `error`.
pub async fn fail(paths: &CommandPaths, entry: &QueueEntryId, error: &anyhow::Error) {
    let failed = queue::fail(paths, entry.clone(), error).await;
    if let Err(error) = failed {
        eprintln!("warning: cannot release the agent queue slot: {error:#}");
    }
}
