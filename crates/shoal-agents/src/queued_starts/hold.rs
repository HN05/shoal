use std::sync::Arc;

use anyhow::Result;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_store::{
    Key,
    agent_queue::AgentQueueKind,
    watches::{Interest, Watch},
};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite};

use crate::Agents;
use crate::protocol::{self, Body, ErrorCode, Response};

/// Keep `entry`'s slot, or a waiting entry out of admission, until the
/// client hangs up or the entry leaves the queue, as when an agent takes it
/// over.
pub async fn hold(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    request_id: u64,
    agents: Arc<Agents>,
    entry: QueueEntryId,
    startup: tokio::sync::OwnedRwLockReadGuard<()>,
) -> Result<()> {
    let interest = Interest::one::<AgentQueueKind>(Key::new(entry.as_str()));
    let mut changed = agents.store.watch_records([interest]);
    if let Err(error) = agents.hold_queue_entry(&entry).await {
        let body = Body::error(ErrorCode::OperationFailed, format!("{error:#}"));
        return protocol::write(&mut stream, &Response::new(request_id, body)).await;
    }
    let held = keep_hold(stream, request_id, &agents, &entry, startup, &mut changed).await;
    agents.release_queue_hold(&entry).await?;
    held
}

async fn keep_hold(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    request_id: u64,
    agents: &Agents,
    entry: &QueueEntryId,
    startup: tokio::sync::OwnedRwLockReadGuard<()>,
    changed: &mut Watch,
) -> Result<()> {
    protocol::write(&mut stream, &Response::new(request_id, Body::Ok)).await?;
    drop(startup);
    let mut closed = [0u8; 1];
    loop {
        tokio::select! {
            _ = changed.changed() => {}
            // The client never writes, so a read completes only when it hangs up.
            _ = stream.read(&mut closed) => return Ok(()),
        }
        if !agents.queue_entry_present(entry).await? {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests;
