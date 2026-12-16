//! Restores a stopped agent's waiting wrapper carries out: queuing one,
//! waiting over the wrapper's link for its admission, and keeping, returning
//! or removing its entry.
use anyhow::{Context, Result, bail};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::agent_queue::{AgentQueueKind, EntryState};
use shoal_store::watches::{Interest, Route};
use shoal_store::{Key, RecordedExecutionKind, State};

use super::{
    Grant, RestoreLink,
    store::{WaitingRestore, record_waiting_restore},
};
use crate::Agents;
use crate::daemon::Daemon;

struct RestoredExecution;

impl Route for RestoredExecution {
    type Source = AgentQueueKind;
    type Target = RecordedExecutionKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        [before, after]
            .into_iter()
            .filter_map(|state| state.get::<AgentQueueKind>(key)?.execution())
            .map(|id| Key::new(id.as_str()))
            .collect()
    }
}

impl Agents {
    /// Queue the automatic restore of `execution`, an agent that protection
    /// stopped in the space `id`, behind the work already waiting. A wrapper
    /// that reattached while waiting keeps its place and waits again.
    pub async fn queue_restore(
        &self,
        daemon: &dyn Daemon,
        execution: &ExecutionId,
        agent: &crate::agent::Agent,
        id: &SpaceId,
    ) -> Result<()> {
        let restore = WaitingRestore {
            space: daemon.spaces().space(&SpaceSelector::id(id)).await?,
            execution: execution.to_owned(),
            agent: agent.to_owned(),
        };
        self.store
            .write(move |db| record_waiting_restore(db, &restore).map(|_| ()))
            .await
    }

    /// Wait until admission hands the queued restore to the wrapper of
    /// `link`, whose agent waits with every process stopped, and return what
    /// admitted it.
    pub async fn await_restore_admission(&self, link: &RestoreLink<'_>) -> Result<Grant> {
        let execution = link.execution();
        let interest = Interest::one::<RestoredExecution>(Key::new(execution.as_str()));
        let mut changed = self.store.watch_records([interest]);
        loop {
            let state = shoal_store::agent_queue::of_execution(&self.store.state(), execution)
                .map(|entry| entry.state);
            match state {
                Some(EntryState::Starting) => {
                    return self
                        .agent_queue
                        .restore_grant(execution)
                        .context("the restore started without admission");
                }
                Some(EntryState::Queued) => {
                    changed.changed().await;
                }
                None => {
                    bail!("the restore is no longer in the agent queue")
                }
            }
        }
    }

    /// Return `execution`'s revoked restore to its place in the queue.
    pub async fn requeue_restore(&self, execution: &ExecutionId) -> Result<()> {
        self.agent_queue.revoke_restore(execution);
        let execution = execution.to_owned();
        self.store
            .write(move |db| {
                super::store::return_restore(db, &execution);
                Ok(())
            })
            .await
    }

    /// Take `execution`'s restore out of the queue, once its agent registered
    /// again or the restore ended without it.
    pub async fn remove_restore(&self, execution: &ExecutionId) {
        let execution = execution.to_owned();
        let removed = (self.store)
            .write(move |tx| end_restore(tx, &execution))
            .await;
        if let Err(error) = removed {
            crate::log!("agent queue: {error:#}");
        }
    }
}

/// Take `execution`'s restore out of the queue, in the transaction that
/// records its agent's registration or the restore's end.
pub fn end_restore(tx: &shoal_store::Write<'_>, execution: &ExecutionId) -> Result<()> {
    let restore = super::store::restore_of(&tx.state(), execution);
    super::store::remove_entries(tx, restore.as_slice())?;
    Ok(())
}

#[cfg(test)]
mod tests;
