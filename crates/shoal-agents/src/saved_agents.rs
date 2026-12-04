//! What each space saved for `shoal resume`, which the store keeps and only
//! the daemon writes: its stopped agents, last sessions and stopped
//! commands, and the sessions of its running agents.
//! [`docs/design/agent-lifecycle.md`](../../../docs/design/agent-lifecycle.md#recovery-records)
//! says who saves what.
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use anyhow::Result;

use crate::Agents;
use crate::daemon::Daemon;
use crate::execution::recovery::{
    LastSession, Record, Saved, SavedEntry, SavedExt as _, StoppedAgent,
};
use crate::follow_ups::FollowUps;
use crate::log;
use crate::time::UnixTime;

impl Agents {
    /// What the space saved: its stopped agents, then its last sessions,
    /// then its stopped commands.
    pub async fn saved_entries(&self, space: &SpaceId) -> Result<Vec<SavedEntry>> {
        let space = space.clone();
        (self.store)
            .read(move |db| rows::of_space(db, &space))
            .await
    }

    /// What the space saved, as listings and restores read it.
    pub async fn saved(&self, space: &SpaceId) -> Result<Saved> {
        Ok(Saved::of_entries(&self.saved_entries(space).await?))
    }

    /// What `execution` saved, in the space it saved it in.
    pub async fn saved_of(&self, execution: &ExecutionId) -> Result<Option<(SpaceId, SavedEntry)>> {
        let execution = execution.clone();
        (self.store)
            .read(move |db| rows::of_execution(db, &execution))
            .await
    }

    /// The executions of the space's stopped agents whose restore the agent
    /// queue is asked to start.
    pub async fn restore_requested(
        &self,
        space: &SpaceId,
    ) -> Result<std::collections::HashSet<ExecutionId>> {
        let space = space.clone();
        let requested = (self.store)
            .read(move |db| rows::restore_requests(db, &space))
            .await?;
        Ok(requested
            .into_iter()
            .map(|(execution, _)| execution)
            .collect())
    }

    /// Run `write`, a change of what spaces saved, and its follow-ups once
    /// it commits.
    pub(crate) async fn write_saved<T: Send + 'static>(
        &self,
        write: impl FnOnce(&shoal_store::Write<'_>) -> Result<(T, FollowUps)> + Send + 'static,
    ) -> Result<T> {
        let (value, follow_ups) = self.store.write(write).await?;
        self.follow_up(follow_ups);
        Ok(value)
    }

    /// Save `last` as one of the space's last sessions, replacing what its
    /// execution saved before.
    pub async fn save_last_session(&self, space: &SpaceId, last: LastSession) -> Result<()> {
        let space = space.clone();
        (self.write_saved(move |tx| {
            let follow_ups = rows::save_last_session(tx, &space, last, UnixTime::now())?;
            Ok(((), follow_ups))
        }))
        .await
    }

    /// Save a restored space's stopped `agents`, which wait for `shoal
    /// resume`, and its `last_sessions`.
    pub async fn save_restored(
        &self,
        space: &SpaceId,
        agents: Vec<StoppedAgent>,
        last_sessions: Vec<LastSession>,
    ) -> Result<()> {
        let space = space.clone();
        (self.write_saved(move |tx| {
            let mut follow_ups = FollowUps::default();
            for agent in agents {
                let record = Record {
                    waiting: None,
                    ..agent.record
                };
                let key = (&space, &agent.execution);
                let saved =
                    rows::save_agent(tx, key, record, Some(rows::Restore::User), agent.stopped_at)?;
                follow_ups = follow_ups.and(saved);
            }
            for last in last_sessions {
                let saved = rows::save_last_session(tx, &space, last, UnixTime::now())?;
                follow_ups = follow_ups.and(saved);
            }
            Ok(((), follow_ups))
        }))
        .await
    }

    /// Forget what `execution`, which the daemon tracks itself, saved.
    pub(crate) async fn forget_tracked(&self, execution: &ExecutionId) -> Result<()> {
        let execution = execution.clone();
        (self.write_saved(move |tx| Ok(((), rows::forget_tracked(tx, &execution)?)))).await
    }

    /// Forget what the space's agents saved and the sessions its running
    /// agents report, as its state goes.
    pub async fn forget_space_saved(&self, space: &SpaceId) {
        let id = space.clone();
        let forgotten = self.write_saved(move |tx| {
            sessions::forget_space(tx, &id)?;
            let executions: Vec<ExecutionId> = (rows::of_space(tx, &id)?.into_iter())
                .map(|entry| entry.execution)
                .collect();
            Ok(((), rows::forget(tx, &id, &executions)?))
        });
        if let Err(error) = forgotten.await {
            log!("what {space} saved not forgotten: {error:#}");
        }
    }

    /// Forget the saved agents and stopped commands of `executions` in the
    /// existing space `selector` names, which a restore that runs without a
    /// tracked wrapper took, releasing the claims on them. Refuses one no
    /// restore holds: only a restore takes what an agent saved, and
    /// discarding it is a request of its own.
    pub async fn forget_restored_in(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        executions: &[ExecutionId],
    ) -> Result<()> {
        let space = daemon.spaces().space(selector).await?;
        let executions = executions.to_vec();
        (self.write_saved(move |tx| {
            rows::refuse_unclaimed(tx, &space.id, &executions)?;
            Ok(((), rows::forget(tx, &space.id, &executions)?))
        }))
        .await
    }
}

pub mod claims;
pub mod import;
pub mod pauses;
pub mod rows;
pub mod saving;
#[cfg(any(test, feature = "test-support"))]
pub mod seeds;
pub mod sessions;
pub mod stored;
