use anyhow::Result;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::protocol::ErrorCode;
use shoal_store::State;

use crate::Agents;
use crate::daemon::Daemon;
use crate::state::QueueKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterFailure {
    AwaitHub,
    End,
}

/// A restore that found another machine out of reach waits for the hub, since
/// its stopped agent comes back once the hub answers. Any other failure ends
/// its entry, for the user to act on.
pub fn after_failure(kind: QueueKind, code: Option<&ErrorCode>) -> AfterFailure {
    match (kind, code) {
        (QueueKind::Restore, Some(ErrorCode::MachineUnreachable)) => AfterFailure::AwaitHub,
        _ => AfterFailure::End,
    }
}

impl Agents {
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

    async fn await_hub_again(&self, id: &QueueEntryId, code: Option<&ErrorCode>) -> Result<bool> {
        // Under the gate, no pass admits the entry before it holds.
        let _gate = self.claim_admission().await?;
        let (owned, code) = (id.to_owned(), code.cloned());
        let returned = (self.store)
            .write(move |tx| {
                let kind = starting_kind(&tx.state(), &owned);
                let after = kind.map(|kind| after_failure(kind, code.as_ref()));
                if after != Some(AfterFailure::AwaitHub) {
                    return Ok(false);
                }
                super::store::return_start(tx, &owned);
                Ok(true)
            })
            .await?;
        if returned {
            self.agent_queue.await_hub(id);
        }
        Ok(returned)
    }
}

fn starting_kind(state: &State, id: &QueueEntryId) -> Option<QueueKind> {
    let entry = shoal_store::agent_queue::get(state, id)?;
    (entry.state == shoal_store::agent_queue::EntryState::Starting).then(|| entry.kind())
}

#[cfg(test)]
mod tests;
