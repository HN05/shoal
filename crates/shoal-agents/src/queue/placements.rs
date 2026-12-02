//! The launches of pooled starts this machine records, which wait for a
//! machine's claim behind a `placement` blocker;
//! `docs/design/hub.md#the-pool` says why.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, params};
use std::collections::HashSet;

use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::time::UnixTime;
use shoal_store::Write;

use crate::Agents;
use crate::daemon::Daemon;
use crate::follow_ups::FollowUps;
use crate::state::{BlockerKind, QueueKind, QueueState};

/// Where the pooled start of a space stands on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PooledStart {
    /// Its launch waits for a machine's claim.
    Waits,
    /// Its launch prepares the space or starts the agent.
    Preparing,
    /// The space is here without its launch: its agent started, or a cancel
    /// took the launch.
    Started,
}

impl Agents {
    /// Where the pooled start of `space` stands here; none without the
    /// space.
    pub async fn pooled_start(&self, space: &SpaceId) -> Result<Option<PooledStart>> {
        let space = space.clone();
        self.store.read(move |db| pooled_start(db, &space)).await
    }

    /// Let the launch that waits for a claim of the pooled start of `space`
    /// go, to take its turn in this machine's queue: this machine claimed
    /// the start, or the pool does not keep it.
    pub async fn release_placement(&self, space: &SpaceId) -> Result<()> {
        let space = space.clone();
        let follow_ups = (self.store)
            .write(move |db| release_placement(db, &space))
            .await?;
        self.follow_up(follow_ups);
        Ok(())
    }

    /// Hold the launch of the pooled start of `space`, which this machine
    /// claimed, behind its placement blocker again while the queue has yet
    /// to admit it, as before the hub returns the claim. Returns whether it
    /// holds it: false once the queue admitted it, or it went.
    pub async fn hold_placement(&self, space: &SpaceId) -> Result<bool> {
        // Under the gate, no admission pass admits the launch meanwhile.
        let _gate = self.claim_admission().await?;
        let space = space.clone();
        self.store.write(move |db| hold_placement(db, &space)).await
    }

    /// The spaces whose launch waits for a claim of their pooled start,
    /// each with when the launch was queued.
    pub async fn placeholders(&self) -> Result<Vec<(SpaceId, UnixTime)>> {
        self.store.read(placeholders).await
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
    let waits: Option<bool> = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM agent_queue_blockers b
                WHERE b.entry_id=q.id AND b.kind=?3)
             FROM agent_queue q WHERE q.space_id=?1 AND q.kind=?2",
            params![space, QueueKind::Launch, BlockerKind::Placement],
            |row| row.get(0),
        )
        .optional()?;
    Ok(Some(match waits {
        Some(true) => PooledStart::Waits,
        Some(false) => PooledStart::Preparing,
        None => PooledStart::Started,
    }))
}

fn placeholders(db: &Connection) -> Result<Vec<(SpaceId, UnixTime)>> {
    let mut statement = db.prepare(
        "SELECT q.space_id, (SELECT record FROM queue_entries WHERE entry_id=q.id) AS record FROM agent_queue q
            JOIN agent_queue_blockers b ON b.entry_id=q.id AND b.kind=?1",
    )?;
    let rows = statement.query_map([BlockerKind::Placement], |row| {
        Ok((row.get(0)?, super::store::record::of(row)?.created_at))
    });
    let mut placeholders = rows?.collect::<rusqlite::Result<Vec<(SpaceId, UnixTime)>>>()?;
    placeholders.sort_by_key(|(_, created_at)| *created_at);
    Ok(placeholders)
}

fn hold_placement(db: &Write<'_>, space: &SpaceId) -> Result<bool> {
    let queued: Option<QueueEntryId> = db
        .query_row(
            "SELECT id FROM agent_queue WHERE space_id=?1 AND kind=?2 AND state=?3",
            params![space, QueueKind::Launch, QueueState::Queued],
            |row| row.get(0),
        )
        .optional()?;
    let Some(entry) = queued else {
        return Ok(false);
    };
    super::blockers::wait_for_placement(db, &entry, space)?;
    Ok(true)
}

fn release_placement(db: &Write<'_>, space: &SpaceId) -> Result<FollowUps> {
    db.execute(
        "DELETE FROM agent_queue_blockers WHERE kind=?1 AND target=?2",
        params![BlockerKind::Placement, space],
    )?;
    Ok(FollowUps::wake_queue())
}
