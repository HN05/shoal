//! Launches their caller runs itself, which the queue keeps for the caller
//! while they wait.
use anyhow::{Result, ensure};
use shoal_daemon_base::callers::Caller;

use crate::Agents;
use crate::daemon::Daemon;
use crate::model::QueueEntry;
use crate::state::QueueKind;
use crate::state::QueueState;
use shoal_ids::queue_entry_ids::QueueEntryId;

impl Agents {
    /// Start the launch `id`, which its caller held while its workspace was
    /// prepared, in the caller. It starts at once when its start asked for that
    /// and nothing blocks it any longer, else when the limits admit it now. One
    /// the limits do not admit waits for the queue, which starts it once the
    /// caller lets go.
    pub async fn queue_claim(&self, daemon: &dyn Daemon, id: &QueueEntryId) -> Result<QueueEntry> {
        let _gate = self.claim_admission().await?;
        // The caller holds it now, and once it lets go the queue takes it.
        self.agent_queue.end_attach_keep(id);
        let entry = self
            .selected_entry(daemon, id.as_str(), Caller::root())
            .await?;
        ensure!(
            entry.kind == QueueKind::Launch,
            "{} is not a launch, so only the agent queue starts it",
            entry.name
        );
        if entry.state != QueueState::Queued {
            return Ok(entry);
        }
        if self.starts_released_at_once(id).await? {
            return self.start_waiting(daemon, entry, true).await;
        }
        if !self.admit_waiting(daemon, Some(id)).await? {
            return self
                .selected_entry(daemon, id.as_str(), Caller::root())
                .await;
        }
        Ok(QueueEntry {
            state: QueueState::Starting,
            position: None,
            ..entry
        })
    }

    /// Whether the waiting launch `id` asked to start at once and nothing
    /// blocks it any longer.
    async fn starts_released_at_once(&self, id: &QueueEntryId) -> Result<bool> {
        let id = id.to_owned();
        let state = self.store.state();
        let waiting = super::store::record::entry(&state, &id)
            .filter(|entry| entry.state() == QueueState::Queued);
        Ok(waiting.is_some_and(|entry| {
            entry.queued.entry().starts_at_once
                && !super::blockers::records::blocked(&state, &id)
                && !entry
                    .space()
                    .is_some_and(|space| self.launch_blocked(&state, space))
        }))
    }
}
