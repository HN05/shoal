//! The launches of pooled starts this machine records, which wait for a
//! machine's claim behind a `placement` blocker;
//! `docs/design/hub.md#the-pool` says why.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, params};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use crate::Agents;
use crate::state::{BlockerKind, QueueKind};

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
    /// go, starting at once once its preparation is done, since the claim
    /// admitted it.
    pub async fn release_placement(&self, space: &SpaceId) -> Result<()> {
        let space = space.clone();
        self.store
            .write(move |db| release_placement(db, &space))
            .await?;
        self.agent_queue.wake();
        Ok(())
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

fn release_placement(db: &Write<'_>, space: &SpaceId) -> Result<()> {
    db.execute(
        "UPDATE agent_queue SET starts_at_once=1 WHERE id IN
            (SELECT entry_id FROM agent_queue_blockers WHERE kind=?1 AND target=?2)",
        params![BlockerKind::Placement, space],
    )?;
    db.execute(
        "DELETE FROM agent_queue_blockers WHERE kind=?1 AND target=?2",
        params![BlockerKind::Placement, space],
    )?;
    Ok(())
}
