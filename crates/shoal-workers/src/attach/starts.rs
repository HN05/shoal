use anyhow::{Result, bail};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::space_names::SpaceName;

use super::{POLL, Target, WAIT};
use crate::{
    client::{connection::CommandPaths, queue},
    model::QueueEntry,
    queued_starts::status::{
        disk_refusal, queued_start_refusal, requeued_launch, returned_to_queue,
    },
    state::QueueState,
};

enum Start {
    Queued(Option<SpaceId>),
    /// Admission returned it to the queue after it started, as `Queued`.
    Returned(Option<SpaceId>),
    Registered(SpaceId),
    Left,
}

impl Start {
    fn workspace(&self) -> Option<&SpaceId> {
        match self {
            Self::Queued(workspace) | Self::Returned(workspace) => workspace.as_ref(),
            Self::Registered(workspace) => Some(workspace),
            Self::Left => None,
        }
    }
}

/// Other sessions of the workspace, such as a shell left after a failed setup,
/// do not count. A launch learns its workspace while it starts. Its agent can
/// register before its terminal host lists its session, so an entry its agent
/// took waits for that session too.
pub async fn entry_session(
    paths: &CommandPaths,
    entry: &QueueEntry,
    execution: Option<&ExecutionId>,
) -> Result<(SpaceId, String)> {
    let deadline = tokio::time::Instant::now() + WAIT;
    let mut workspace = entry.space().cloned();
    let mut returned = false;
    loop {
        // Read before the sessions: an entry that left without an agent
        // before they were read, with no agent session among them, did not
        // start in one.
        let start = entry_start(paths, entry).await?;
        // Disk protection holds a returned entry until the user frees
        // space. Other holds, such as a wait for the hub, pass on their own.
        let returns = matches!(start, Start::Returned(_));
        if returns
            && !returned
            && let Some(refusal) = disk_refusal(paths, entry).await
        {
            return Err(refusal);
        }
        returned = returns;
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

fn settled(
    name: &SpaceName,
    start: &Start,
    found: Option<(SpaceId, String)>,
) -> Result<Option<(SpaceId, String)>> {
    match (found, start) {
        (Some(found), _) => Ok(Some(found)),
        (None, Start::Left) => bail!("{name} did not start; shoal alert list shows why"),
        (None, Start::Queued(_) | Start::Returned(_) | Start::Registered(_)) => Ok(None),
    }
}

/// The daemon records the workspace an agent took an entry in as the entry
/// goes, so an entry gone without that record left without an agent.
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
        // Nothing starts it until the user has the setup run again.
        Some(QueueEntry {
            name,
            setup_hold: Some(hold),
            ..
        }) => {
            bail!("{name} did not start: {hold}. The agent remains queued")
        }
        Some(queued) if returned_to_queue(entry, queued) => {
            Ok(Start::Returned(queued.space().cloned()))
        }
        Some(queued) => Ok(Start::Queued(queued.space().cloned())),
        None => {
            if let Some(workspace) = queue::started_workspace(paths, entry.id.clone()).await? {
                return Ok(Start::Registered(workspace));
            }
            match requeued_launch(entry, &entries) {
                Some(queued) => Err(queued_start_refusal(paths, queued).await),
                None => Ok(Start::Left),
            }
        }
    }
}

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
