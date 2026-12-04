//! The launches of the pooled starts this machine claimed, which it records
//! and may return while their agents have yet to start;
//! `docs/design/hub.md#the-pool` says why.
use anyhow::Result;
use rusqlite::{Connection, params};
use std::collections::HashSet;

use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};

use crate::Agents;
use crate::daemon::Daemon;
use crate::state::QueueKind;

/// Where the pooled start of a space stands on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PooledStart {
    /// Its launch waits in the queue, or for the space's preparation.
    Queued,
    /// Its agent started.
    Started,
    /// The space is here without its launch or an agent.
    Unqueued,
}

impl Agents {
    /// Where the pooled start of `space` stands here; none without the
    /// space.
    pub async fn pooled_start(&self, space: &SpaceId) -> Result<Option<PooledStart>> {
        let space = space.clone();
        self.store.read(move |db| pooled_start(db, &space)).await
    }

    /// Whether `agent.max_heavy_running` of `repository` lets one more heavy
    /// agent run beside the slots used there, as a claim it admits would.
    pub async fn repository_has_room(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
    ) -> Result<bool> {
        let light = self.light(daemon).await?;
        let slots = self.occupied_slots(daemon, &HashSet::new(), &light).await?;
        let jobs = daemon.jobs().job_activities().await?;
        let repositories = vec![repository.clone()];
        let limits = self
            .agent_limits(daemon, repositories, &slots, &jobs)
            .await?;
        let Some(Some(limit)) = limits.repositories.get(repository) else {
            return Ok(true);
        };
        let used = (slots.iter())
            .filter(|slot| slot.repository.as_ref() == Some(repository))
            .count();
        Ok(used < usize::try_from(*limit).unwrap_or(usize::MAX))
    }
}

fn pooled_start(db: &Connection, space: &SpaceId) -> Result<Option<PooledStart>> {
    if shoal_store::spaces::facts(db, space)?.is_none() {
        return Ok(None);
    }
    let queued = shoal_store::exists(
        db,
        "SELECT 1 FROM agent_queue WHERE space_id=?1 AND kind=?2",
        params![space, QueueKind::Launch],
    )?;
    if queued {
        return Ok(Some(PooledStart::Queued));
    }
    // Its setup runs as an execution too, before any agent starts.
    let executions = shoal_store::executions(db, space)?;
    let running = executions.iter().any(|execution| execution.agent.is_some());
    Ok(Some(match running || agent_saved(db, space)? {
        true => PooledStart::Started,
        false => PooledStart::Unqueued,
    }))
}

/// Whether an agent of `space` ran and a stop saved it, or it left its last
/// session, as once its execution went.
fn agent_saved(db: &Connection, space: &SpaceId) -> Result<bool> {
    let saved = shoal_store::exists(
        db,
        "SELECT 1 FROM saved_work WHERE space_id=?1 AND stage!='command'",
        [space],
    )?;
    Ok(saved
        || shoal_store::exists(
            db,
            "SELECT 1 FROM agent_sessions WHERE space_id=?1",
            [space],
        )?)
}
