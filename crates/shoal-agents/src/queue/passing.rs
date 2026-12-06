//! Starts that failed for a passing reason, whose entry waits it out in the
//! queue instead of ending.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _};
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::protocol::ErrorCode;

use crate::Agents;
use crate::daemon::Daemon;
use crate::state::{QueueKind, QueueState};

/// What a failed start leaves of its entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterFailure {
    /// The entry waits in the queue again until this machine reaches the hub.
    AwaitHub,
    /// The entry ends.
    End,
}

/// What the failure of a start of `kind`, which the daemon refused with
/// `code`, leaves. A restore that found another machine out of reach waits
/// for the hub, since its stopped agent comes back once the hub answers.
/// Any other failure ends its entry, for the user to act on.
pub fn after_failure(kind: QueueKind, code: Option<&ErrorCode>) -> AfterFailure {
    match (kind, code) {
        (QueueKind::Restore, Some(ErrorCode::MachineUnreachable)) => AfterFailure::AwaitHub,
        _ => AfterFailure::End,
    }
}

impl Agents {
    /// End the starting entry `id`, whose start failed with `error`, which
    /// the daemon refused with `code`, or return it to the queue when the
    /// failure passes, as [`after_failure`] decides.
    pub async fn end_failed_start(
        &self,
        daemon: &dyn Daemon,
        id: &QueueEntryId,
        error: &str,
        code: Option<&ErrorCode>,
    ) -> Result<()> {
        if self.await_hub_again(id, code).await? {
            crate::log!("agent queue: {id} waits for the hub: {error}");
            return Ok(());
        }
        self.fail_queue_entry(daemon, id, error).await
    }

    /// Return the starting entry `id` to the queue until this machine reaches
    /// the hub, when the failure the daemon refused with `code` leaves it to
    /// wait, returning whether it did.
    async fn await_hub_again(&self, id: &QueueEntryId, code: Option<&ErrorCode>) -> Result<bool> {
        // Under the gate, no pass admits the entry before it holds.
        let _gate = self.claim_admission().await?;
        let (owned, code) = (id.to_owned(), code.cloned());
        let returned = (self.store)
            .write(move |tx| {
                let kind = starting_kind(tx, &owned)?;
                let after = kind.map(|kind| after_failure(kind, code.as_ref()));
                if after != Some(AfterFailure::AwaitHub) {
                    return Ok(false);
                }
                super::store::return_start(tx, &owned)?;
                Ok(true)
            })
            .await?;
        if returned {
            self.agent_queue.await_hub(id);
        }
        Ok(returned)
    }
}

/// The kind of the entry `id` while it starts.
fn starting_kind(db: &Connection, id: &QueueEntryId) -> Result<Option<QueueKind>> {
    Ok(db
        .query_row(
            "SELECT kind FROM agent_queue WHERE id=?1 AND state=?2",
            rusqlite::params![id, QueueState::Starting],
            |row| row.get(0),
        )
        .optional()?)
}

#[cfg(test)]
mod tests;
