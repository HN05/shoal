//! Whether the agent queue's pass has anything to settle or admit, read
//! before it claims the queue's gate, so a pass with nothing to do writes
//! nothing.
use anyhow::Result;
use rusqlite::Connection;

use crate::Agents;

impl Agents {
    /// Whether a pass has work: an entry in the queue, a restore a stopped
    /// agent requested, a waiting one-shot run, or a restart whose new
    /// wrapper starts from the queue. What adds work after this read wakes
    /// the queue again: a write to the store, or the queue's own wake.
    pub(crate) async fn dispatch_pending(&self) -> Result<bool> {
        // A pause, its reclaim's included, ends once it lasts too long, and
        // a displacement holds only while its waiting work does.
        let queue = &self.agent_queue;
        if !queue.waiting_oneshots().is_empty() || queue.any_paused() || queue.any_displaced() {
            return Ok(true);
        }
        self.store.read(stored_work).await
    }
}

/// Whether the queue holds an entry, in any state, a stopped agent
/// requested a restore for the queue to record, or a restart's new wrapper
/// starts from an entry the pass may find gone.
fn stored_work(db: &Connection) -> Result<bool> {
    let renewals = crate::restarts::record::renewals(db)?;
    Ok(shoal_store::exists(db, "SELECT 1 FROM agent_queue", [])?
        || super::stopped::restore_requested(db)?
        || renewals.iter().any(|renewal| renewal.entry.is_some()))
}

#[cfg(test)]
mod tests;
