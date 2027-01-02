use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;

use anyhow::Result;

use crate::Agents;
use crate::execution::recovery::{
    LastSession, Record, Saved, SavedEntry, SavedExt as _, StoppedAgent,
};
use crate::follow_ups::FollowUps;
use crate::log;
use crate::time::UnixTime;

impl Agents {
    pub async fn saved_entries(&self, space: &SpaceId) -> Result<Vec<SavedEntry>> {
        Ok(rows::of_space(&self.store.state(), space))
    }

    pub async fn saved(&self, space: &SpaceId) -> Result<Saved> {
        Ok(Saved::of_entries(&self.saved_entries(space).await?))
    }

    pub async fn saved_of(&self, execution: &ExecutionId) -> Result<Option<(SpaceId, SavedEntry)>> {
        Ok(rows::of_execution(&self.store.state(), execution))
    }

    pub async fn restore_requested(
        &self,
        space: &SpaceId,
    ) -> Result<std::collections::HashSet<ExecutionId>> {
        let requested = rows::restore_requests(&self.store.state(), space);
        Ok(requested
            .into_iter()
            .map(|(execution, _)| execution)
            .collect())
    }

    pub(crate) async fn write_saved<T: Send + 'static>(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        write: impl FnOnce(&shoal_store::Write<'_>) -> Result<(T, FollowUps)> + Send + 'static,
    ) -> Result<T> {
        let (value, follow_ups) = self.store.write(write).await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(value)
    }

    pub async fn save_last_session(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &SpaceId,
        last: LastSession,
    ) -> Result<()> {
        let space = space.clone();
        (self.write_saved(daemon, move |tx| {
            let follow_ups = rows::save_last_session(tx, &space, last, UnixTime::now())?;
            Ok(((), follow_ups))
        }))
        .await
    }

    pub async fn save_restored(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &SpaceId,
        agents: Vec<StoppedAgent>,
        last_sessions: Vec<LastSession>,
    ) -> Result<()> {
        let space = space.clone();
        (self.write_saved(daemon, move |tx| {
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

    pub async fn forget_space_saved(&self, daemon: &dyn crate::daemon::Daemon, space: &SpaceId) {
        let id = space.clone();
        let forgotten = self.write_saved(daemon, move |tx| {
            sessions::forget_space(tx, &id);
            let executions: Vec<ExecutionId> = (rows::of_space(&tx.state(), &id).into_iter())
                .map(|entry| entry.execution)
                .collect();
            Ok(((), rows::forget(tx, &id, &executions)?))
        });
        if let Err(error) = forgotten.await {
            log!("what {space} saved not forgotten: {error:#}");
        }
    }
}

pub mod claims;
pub mod cleared;
pub mod pauses;
pub mod rows;
pub mod saving;
#[cfg(any(test, feature = "test-support"))]
pub mod seeds;
pub mod sessions;
pub mod stored;
