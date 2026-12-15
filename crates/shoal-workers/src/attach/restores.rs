//! Starting the queued restore of an agent an attach wakes, and waiting
//! until a started queue entry's agent runs in a session.
use std::time::Duration;

use anyhow::{Result, bail};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;

use super::{Attaching, Target, entry_session, sessions::Steps};
use crate::terminal::Session;
use crate::{
    client::{connection::CommandPaths, queue},
    model::QueueEntry,
    state::{QueueKind, QueueState},
};

/// How long to wait for the agent's session, which setup comes before.
pub(super) const WAIT: Duration = Duration::from_secs(600);
pub(super) const POLL: Duration = Duration::from_millis(200);

impl<A: Attaching> Steps<'_, A> {
    /// Start the queued restore of the agent Shoal stopped as `execution`,
    /// unless it is already starting, and wait until it runs again in its
    /// session, where its wrapper waits; `false` when no restore of it
    /// waits in the queue.
    pub async fn resume_stopped(&self, execution: &ExecutionId) -> Result<bool> {
        let restores = |entry: &QueueEntry| {
            entry.kind == QueueKind::Restore && entry.execution.as_ref() == Some(execution)
        };
        self.resume_queued(restores, Some(execution)).await
    }

    /// Start the queued restore of an agent of the space `space`, as
    /// [`Self::resume_stopped`] does; `false` when none waits in the queue.
    /// The daemon starts such a restore as a new execution, so any agent
    /// session of the space counts: the space showed none.
    pub async fn resume_space(&self, space: &SpaceId) -> Result<bool> {
        self.resume_queued(restores_of(space), None).await
    }

    /// Start the queued restore of an agent of the space `space`, as
    /// [`Self::resume_space`] does, without waiting for it to run in a
    /// terminal session, which an agent served over ACP has none of.
    pub(super) async fn start_restore(&self, space: &SpaceId) -> Result<()> {
        self.start_queued(restores_of(space)).await.map(drop)
    }

    /// The session the agent the start of `entry` started runs in, once it
    /// runs there, as `queue start --attach` attaches to it.
    pub(super) async fn started_session(&self, entry: &QueueEntry) -> Result<(Target, Session)> {
        let (workspace, session) = entry_session(self.paths, entry, None).await?;
        let target = Target::by_id(self.paths, workspace).await?;
        let sessions = target.sessions(self.paths).await?;
        self.awake_session(target, Some(session), sessions).await
    }

    /// Wait for the starting launch in `space`, refusing one that remains
    /// queued instead of selecting its empty terminal. Returns whether a
    /// launch started there.
    pub(super) async fn await_launch(&self, space: &SpaceId) -> Result<bool> {
        let entries = queue::entries(self.paths).await?;
        let launch = entries
            .iter()
            .find(|entry| entry.kind == QueueKind::Launch && entry.space() == Some(space));
        match launch {
            Some(entry) if entry.state == QueueState::Queued => {
                Err(crate::queued_starts::status::queued_launch_refusal(self.paths, entry).await)
            }
            Some(entry) if entry.state == QueueState::Starting => {
                self.attaching.resuming(entry)?;
                entry_session(self.paths, entry, None).await?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Start the first queued entry that `picks` picks, unless it is already
    /// starting, and wait until its agent runs in a session, only
    /// `execution`'s when given. Fails once the entry leaves the queue
    /// without an agent. Returns `false` when none waits.
    async fn resume_queued(
        &self,
        picks: impl Fn(&QueueEntry) -> bool,
        execution: Option<&ExecutionId>,
    ) -> Result<bool> {
        let Some(entry) = self.start_queued(picks).await? else {
            return Ok(false);
        };
        entry_session(self.paths, &entry, execution).await?;
        Ok(true)
    }

    /// Start the first queued entry that `picks` picks, unless it is already
    /// starting, and tell the user; the entry as it starts, none when none
    /// waits.
    async fn start_queued(
        &self,
        picks: impl Fn(&QueueEntry) -> bool,
    ) -> Result<Option<QueueEntry>> {
        let entries = queue::entries(self.paths).await?;
        let Some(restore) = entries.into_iter().find(picks) else {
            return Ok(None);
        };
        let entry = match restore.state {
            QueueState::Queued => start_waiting(self.paths, restore).await?,
            QueueState::Starting => restore,
            QueueState::Failed => bail!("the restore of {} failed", restore.name),
        };
        self.attaching.resuming(&entry)?;
        Ok(Some(entry))
    }
}

/// Whether a queue entry is a restore of an agent of the space `space`.
fn restores_of(space: &SpaceId) -> impl Fn(&QueueEntry) -> bool {
    move |entry| entry.kind == QueueKind::Restore && entry.space() == Some(space)
}

/// Start `entry`, which a read of the queue showed waiting, and return the
/// entry as it starts. The daemon reports an entry that started meanwhile as
/// it is, but one whose agent took it has left the queue, and the daemon
/// refuses it as one it no longer holds.
async fn start_waiting(paths: &CommandPaths, entry: QueueEntry) -> Result<QueueEntry> {
    let refused = match queue::start(paths, entry.id.to_string(), None).await {
        Ok(started) => return Ok(started),
        Err(refused) => refused,
    };
    let Ok(entries) = queue::entries(paths).await else {
        return Err(refused);
    };
    left_meanwhile(entry, &entries).ok_or(refused)
}

/// `entry` as it starts when it has left `entries`, the queue read after
/// the daemon refused to start it. [`entry_session`] then learns whether
/// its agent took it. An entry still in the queue keeps the refusal.
fn left_meanwhile(mut entry: QueueEntry, entries: &[QueueEntry]) -> Option<QueueEntry> {
    if entries.iter().any(|queued| queued.id == entry.id) {
        return None;
    }
    entry.state = QueueState::Starting;
    entry.position = None;
    Some(entry)
}

#[cfg(test)]
mod tests;
