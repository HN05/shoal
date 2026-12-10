//! Starting the queued restore of an agent an attach wakes, and waiting
//! until a started queue entry's agent runs in a session.
use std::time::Duration;

use anyhow::{Result, bail};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;

use super::{Attaching, Target, sessions::Steps};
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
        self.awake_session(target, Some(session)).await
    }

    /// Wait until the agent a launch is starting in the space `space` runs
    /// in its session, as one a start that attaches to it at once asked to
    /// start now; `false` when no launch is starting there.
    pub(super) async fn await_starting_launch(&self, space: &SpaceId) -> Result<bool> {
        let starting = |entry: &QueueEntry| {
            let starting = entry.kind == QueueKind::Launch && entry.state == QueueState::Starting;
            starting && entry.space() == Some(space)
        };
        self.resume_queued(starting, None).await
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

/// Where a queue entry's start stands, as one poll reads it.
enum Start {
    /// It waits or starts in the queue, in the workspace it names, if any.
    Queued(Option<SpaceId>),
    /// Its agent registered in the workspace, which took the entry.
    Registered(SpaceId),
    /// It left the queue without an agent registering for it.
    Left,
}

impl Start {
    fn workspace(&self) -> Option<&SpaceId> {
        match self {
            Self::Queued(workspace) => workspace.as_ref(),
            Self::Registered(workspace) => Some(workspace),
            Self::Left => None,
        }
    }
}

/// The ID of the workspace `entry` starts its agent in, and the name of the
/// terminal session the agent runs in, once it runs there. Other sessions
/// of the workspace, such as a shell left after a failed setup, do not
/// count. When given, only `execution`'s session counts.
///
/// A launch learns its workspace while it starts. Its agent can register
/// before its terminal host lists its session, so an entry its agent took
/// waits for that session too.
pub async fn entry_session(
    paths: &CommandPaths,
    entry: &QueueEntry,
    execution: Option<&ExecutionId>,
) -> Result<(SpaceId, String)> {
    let deadline = tokio::time::Instant::now() + WAIT;
    let mut workspace = entry.space().cloned();
    loop {
        // Read before the sessions: an entry that left without an agent
        // before they were read, with no agent session among them, did not
        // start in one.
        let start = entry_start(paths, entry).await?;
        if let Some(opened) = start.workspace() {
            workspace = Some(opened.to_owned());
        }
        let found = match &workspace {
            Some(id) => (agent_session_name(paths, id, execution).await?)
                .map(|session| (id.clone(), session)),
            None => None,
        };
        if let Some(found) = settled(&entry.name, &start, found)? {
            return Ok(found);
        }
        if tokio::time::Instant::now() >= deadline {
            let attach = match &workspace {
                Some(id) => crate::client::spaces::shown(paths, id).await.to_string(),
                None => String::new(),
            };
            bail!(
                "{} has no agent session after {} seconds; shoal attach {attach} attaches once it has one",
                entry.name,
                WAIT.as_secs()
            );
        }
        tokio::time::sleep(POLL).await;
    }
}

/// What a poll that read `start` concludes from `found`, the workspace and
/// session the agent runs in, if any: that session, `None` to poll again,
/// or the refusal of the entry `name` that left the queue without an agent.
fn settled(
    name: &SpaceName,
    start: &Start,
    found: Option<(SpaceId, String)>,
) -> Result<Option<(SpaceId, String)>> {
    match (found, start) {
        (Some(found), _) => Ok(Some(found)),
        (None, Start::Left) => bail!("{name} did not start; shoal alert list shows why"),
        (None, Start::Queued(_) | Start::Registered(_)) => Ok(None),
    }
}

/// Where the start of `entry` stands, refusing one that failed with its
/// error. The daemon records the workspace an agent took an entry in as the
/// entry goes, so an entry gone without that record left without an agent.
async fn entry_start(paths: &CommandPaths, entry: &QueueEntry) -> Result<Start> {
    let current = (queue::entries(paths).await?)
        .into_iter()
        .find(|queued| queued.id == entry.id);
    match current {
        Some(failed) if failed.state == QueueState::Failed => {
            let error = failed.error.as_deref().unwrap_or("its start failed");
            bail!(
                "{} did not start: {error}; shoal resume starts it again",
                entry.name
            )
        }
        Some(queued) => Ok(Start::Queued(queued.space().cloned())),
        None => Ok(
            match queue::started_workspace(paths, entry.id.clone()).await? {
                Some(workspace) => Start::Registered(workspace),
                None => Start::Left,
            },
        ),
    }
}

/// The name of the terminal session `shoal attach` takes in which the
/// daemon recorded the agent of the space with the ID `id` running, only
/// `execution`'s when given.
async fn agent_session_name(
    paths: &CommandPaths,
    id: &SpaceId,
    execution: Option<&ExecutionId>,
) -> Result<Option<String>> {
    let target = Target::by_id(paths, id.clone()).await?;
    let sessions = target.sessions(paths).await?;
    let session = super::sessions::agent_session(sessions, execution);
    Ok(session.map(|session| session.name))
}

#[cfg(test)]
mod tests;
