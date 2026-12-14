//! The operations a stopped daemon left unfinished, which the next one
//! quarantines at startup while it holds the startup lock and before it
//! audits or serves anything.
use std::sync::Arc;

use anyhow::{Context, Result};
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::Write;
use shoal_store::transitions::Transition;

use super::store::Store;
use crate::Spaces;
use crate::daemon::Records;
use crate::state::WorkspaceState;

impl Spaces {
    /// Runs in one transaction of its own, after the store's migration.
    pub async fn interrupted_operations(&self) -> Result<()> {
        interrupted_operations(&self.store, self.records.clone()).await
    }
}

/// Also marks what other subsystems record, through `records`, in the same
/// transaction of its own.
pub async fn interrupted_operations(store: &Store, records: Arc<dyn Records>) -> Result<()> {
    store
        .write(move |tx| {
            records.leases().interrupt_clean_requests(tx)?;
            records.executions().interrupt_executions(tx)?;
            super::lifecycle::fail_interrupted_removals(tx)?;
            fail_interrupted_workspaces(tx)
        })
        .await
        .context("quarantine interrupted operations at daemon startup")
}

/// Fail each workspace a lifecycle operation held when the daemon stopped,
/// except one whose preparation waits, which goes on waiting.
fn fail_interrupted_workspaces(tx: &Write<'_>) -> Result<()> {
    const INTERRUPTED: &str = "daemon stopped during workspace operation; inspect before cleanup";
    let transient: Vec<WorkspaceState> = WorkspaceState::transient().collect();
    let state = tx.state();
    let held: Vec<(WorktreeId, WorkspaceState)> = (shoal_store::spaces::workspace_rows(&state))
        .filter(|workspace| transient.contains(&workspace.state))
        .filter(|workspace| {
            !(shoal_store::spaces::working_in(&state, &workspace.id))
                .any(|space| crate::starts::waiting::records::waiting(&state, &space.id))
        })
        .map(|workspace| (workspace.id.clone(), workspace.state))
        .collect();
    for (id, state) in &held {
        let failed = WorkspaceState::Failed;
        match crate::workspace::lifecycle::move_to(tx, id, &[*state], failed, Some(INTERRUPTED))? {
            // Nothing else runs before the daemon serves.
            Transition::Moved | Transition::Stale(_) | Transition::Gone => {}
        }
    }
    Ok(())
}
