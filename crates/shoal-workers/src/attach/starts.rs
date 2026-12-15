//! Waiting for the agent of a particular queue entry before attaching.
use anyhow::{Result, bail};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::space_names::SpaceName;

use super::{POLL, Target, WAIT};
use crate::{
    client::{connection::CommandPaths, queue},
    model::QueueEntry,
    state::{QueueKind, QueueState},
};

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
    let entries = queue::entries(paths).await?;
    let current = entries.iter().find(|queued| queued.id == entry.id);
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
                None if requeued_launch(entry, &entries) => {
                    return Err(queued_launch_refusal(paths, entry).await);
                }
                None => Start::Left,
            },
        ),
    }
}

fn requeued_launch(entry: &QueueEntry, entries: &[QueueEntry]) -> bool {
    entry.kind == QueueKind::Launch
        && entry.space().is_some()
        && entries.iter().any(|queued| {
            queued.id != entry.id
                && queued.kind == QueueKind::Launch
                && queued.state == QueueState::Queued
                && queued.space() == entry.space()
        })
}

pub(super) async fn queued_launch_refusal(
    paths: &CommandPaths,
    entry: &QueueEntry,
) -> anyhow::Error {
    let disk = queue::on_machine(paths, shoal_protocol::hub::Location::Here)
        .await
        .ok()
        .and_then(|queue| queue.disk);
    match disk {
        Some(disk) => anyhow::anyhow!(
            "{} did not start: disk protection blocks this launch. The agent remains queued. {}. Run `shoal status` on {} outside a space to see the current disk problem",
            entry.name,
            disk.summary(),
            disk.machine
        ),
        None => anyhow::anyhow!(
            "{} did not start; the agent remains queued. Run `shoal queue` on the launch machine to see what holds it",
            entry.name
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
