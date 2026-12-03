//! The records spaces coordinate through: approval requests and threads.
use anyhow::Result;
use clap_complete::engine::CompletionCandidate;

use crate::client::connection::CommandPaths;
use shoal_protocol::approvals::DecisionStatus;
use shoal_protocol::threads::ThreadState;

/// The pending approval requests the caller reads.
pub(super) async fn approval_requests(paths: &CommandPaths) -> Result<Vec<CompletionCandidate>> {
    let requests = crate::client::approvals::list(paths, None).await?;
    Ok(requests
        .iter()
        .filter(|r| r.status == DecisionStatus::Pending)
        .map(|r| {
            CompletionCandidate::new(r.number.to_string())
                .help(Some(crate::cli::commands::approval_summary(r).into()))
        })
        .collect())
}

/// The open threads the caller takes part in.
pub(super) async fn threads(paths: &CommandPaths) -> Result<Vec<CompletionCandidate>> {
    let threads = crate::client::threads::list(paths, None, ThreadState::Open)
        .await?
        .threads;
    Ok(threads
        .iter()
        .map(|thread| {
            CompletionCandidate::new(thread.number.to_string())
                .help(Some(crate::cli::commands::thread_summary(thread).into()))
        })
        .collect())
}
