//! What a machine reports to the hub of each of its spaces.
use crate::log;
use shoal_daemon_base::callers::Caller;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use tokio::time::Instant;

use anyhow::Result;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    agent::Agent,
    approvals::{ApprovalRequest, DecisionStatus},
    config::permissions::Permissions,
    hub::directory::{RegisteredRepository, RepositoryOrigin, Resumable, SpaceSummary},
    list_status::ListStatus,
    model::{QueueEntry, Repository, RunningAgent, Space},
    state::QueueState,
    threads::Thread,
};
use shoal_store::tree::OwnAgents;

use crate::{Hub, daemon::Daemon};

/// How long a repository's origin stays as reports read it before they
/// read it again, so a changed origin reaches the hub without a Git read
/// on every change.
const ORIGIN_FRESH: Duration = Duration::from_secs(5 * 60);

/// The URLs of the origins of this machine's repositories as reports last
/// read them, each with when.
#[derive(Default)]
pub(super) struct Origins(HashMap<RepositoryId, (Option<String>, Instant)>);

impl Origins {
    /// `repository` as other machines tell it: its origin, by the key
    /// repositories match by and the URL it is cloned from, read again once
    /// [`ORIGIN_FRESH`] passed, and the name it has now.
    pub(super) async fn of(&mut self, repository: &Repository) -> RepositoryOrigin {
        let url = match self.0.get(&repository.id) {
            Some((url, read)) if read.elapsed() < ORIGIN_FRESH => url.clone(),
            _ => {
                // A checkout whose origin cannot be read matches no other
                // machine's.
                let read = crate::repository::remote_url_from_source(&repository.source).await;
                let url = read.unwrap_or_default();
                let entry = (url.clone(), Instant::now());
                self.0.insert(repository.id.clone(), entry);
                url
            }
        };
        RepositoryOrigin {
            origin: url.as_deref().map(shoal_protocol::repository::url_key),
            url,
            name: repository_name(repository),
        }
    }
}

impl Hub {
    pub(super) async fn space_summaries(
        &self,
        daemon: &dyn Daemon,
        origins: &mut Origins,
    ) -> Result<HashMap<SpaceId, SpaceSummary>> {
        let spaces = daemon.spaces().listed_spaces(Caller::root()).await?;
        let saved = daemon.saved().saved_summaries(Caller::root()).await?;
        let stopped = (saved.iter())
            .filter(|saved| saved.unfinished)
            .map(|saved| saved.space.clone())
            .collect();
        let mut threads = daemon.threads().open_threads().await?;
        // Only a pending review's writer's side reads its comments, which
        // another machine cannot check.
        threads.retain(|thread| !thread.held);
        // Other machines read them, where their files' paths name nothing.
        let machine = self.machine_name(daemon).await;
        (threads.iter_mut()).for_each(|thread| thread.files_kept_on(&machine));
        let mut approvals = daemon.approvals().approval_requests(None).await?;
        approvals.retain(|request| request.status == DecisionStatus::Pending);
        let running = running_agents(daemon.agents().running_agents().await?);
        let records = self.records.clone();
        let parents = (self.store)
            .read(move |db| records.spaces().parent_ids(db))
            .await?;
        let with_agents = daemon.spaces().with_agents().await?;
        let around = Around {
            stopped,
            saved: saved.into_iter().map(|saved| saved.space).collect(),
            stoppable: daemon.agents().stoppable().await?,
            working: daemon.agents().working_agent_spaces().await?,
            awaiting: daemon.links().awaiting_activity().await?,
            own: daemon.agents().own_agents().await?,
            queued: daemon.queue_view().visible_queue().await?,
            threads,
            approvals,
            parents,
            agents: with_agents,
            running,
        };
        let repositories = daemon.registrations().repositories().await?;
        let unsent = self.unsent_changes().await?;
        let mut unfinished = daemon.spaces().unfinished_branches().await?;
        let mut summaries = HashMap::new();
        for space in spaces {
            let repository = (space.repository_id.as_ref())
                .and_then(|id| repositories.iter().find(|repository| &repository.id == id));
            let repository = match repository {
                Some(repository) => Some(origins.of(repository).await),
                None => None,
            };
            let permissions = self.reported_permissions(daemon, &space).await;
            let chat_modes = daemon
                .permissions()
                .chat_modes(&space)
                .await
                .unwrap_or_default();
            let mut summary = summary(space, repository, &around);
            summary.permissions = permissions;
            summary.chat_modes = chat_modes;
            summary.unsent_since = unsent.get(&summary.id).copied();
            summary.unfinished = unfinished.remove(&summary.id).map(Box::new);
            summaries.insert(summary.id.clone(), summary);
        }
        Ok(summaries)
    }
}

impl Hub {
    /// Each repository this machine registers, as other machines tell it.
    pub(super) async fn registrations(
        &self,
        daemon: &dyn Daemon,
        origins: &mut Origins,
    ) -> Result<Vec<RegisteredRepository>> {
        let mut registered = Vec::new();
        for repository in daemon.registrations().repositories().await? {
            registered.push(RegisteredRepository {
                repository: origins.of(&repository).await,
                shared: repository.shared_url.is_some(),
                id: repository.id,
            });
        }
        Ok(registered)
    }

    /// The effective permissions of `space`, which narrow those of the
    /// spaces below it on other machines; none while they cannot be read.
    async fn reported_permissions(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
    ) -> Option<Permissions> {
        let repository = space.repository_id.as_ref();
        match daemon
            .permissions()
            .space_permissions(&space.id, repository)
            .await
        {
            Ok(permissions) => Some(permissions),
            Err(error) => {
                log!(
                    "hub: could not report the permissions of {}: {error:#}",
                    space.name
                );
                None
            }
        }
    }
}

/// What a summary reads besides a space's record. It holds the spaces whose
/// stop saved work to restore, those with any stopped work or last
/// sessions, those `shoal stop --all` stops, those whose agent can still
/// report on its own, those that await their items' activity, and those with
/// an agent of their own. It holds the agents queued
/// to start or whose launch failed, every space's open threads and pending
/// approval requests, and the space above each, which may run elsewhere.
/// It holds the spaces with an agent, and the agent that runs in each.
struct Around {
    stopped: HashSet<SpaceId>,
    saved: HashSet<SpaceId>,
    stoppable: HashSet<SpaceId>,
    working: HashSet<SpaceId>,
    awaiting: HashSet<SpaceId>,
    own: OwnAgents,
    queued: Vec<QueueEntry>,
    threads: Vec<Thread>,
    approvals: Vec<ApprovalRequest>,
    parents: HashMap<SpaceId, SpaceId>,
    agents: HashSet<SpaceId>,
    running: HashMap<SpaceId, Agent>,
}

/// The agent each space runs among `agents`, by name, where Shoal did not
/// stop it.
fn running_agents(agents: Vec<RunningAgent>) -> HashMap<SpaceId, Agent> {
    (agents.into_iter())
        .filter(|running| running.stopped.is_none())
        .filter_map(|running| Some((running.space_id, running.agent?)))
        .collect()
}

/// The summary of `space`, of `repository`, with what `around` holds of it.
fn summary(space: Space, repository: Option<RepositoryOrigin>, around: &Around) -> SpaceSummary {
    let worktree = space.space_ref().worktree;
    let (id, number, name) = (space.id.clone(), space.number, space.name.clone());
    let parent = around.parents.get(&space.id).cloned();
    let agent = around.agents.contains(&space.id);
    let running = around.running.get(&space.id).cloned();
    let (mode, progress, task) = (space.mode.clone(), space.progress.clone(), space.task());
    let agent_state = space.agent_state.map(|status| status.state);
    let space_state = Some(space.space_state.clone());
    let stopped = around.stopped.contains(&id);
    let resumable = resumable(&space, around);
    // A done space works its issues no more.
    let issues = match space.done() {
        true => Vec::new(),
        false => (space.links.issues.iter())
            .map(|issue| issue.url.clone())
            .collect(),
    };
    let prs = (space.links.prs.iter()).map(|pr| pr.url.clone()).collect();
    let status = match space.into_workspace() {
        Ok(workspace) => ListStatus::of_queued_workspace(&workspace, stopped, &around.queued),
        Err(chat) => ListStatus::of_chat(&chat),
    };
    let threads = (around.threads.iter())
        .filter(|thread| thread.space_id == id)
        .cloned()
        .collect();
    let approvals = (around.approvals.iter())
        .filter(|request| request.space_id == id)
        .cloned()
        .collect();
    SpaceSummary {
        stoppable: around.stoppable.contains(&id),
        works: around.working.contains(&id),
        awaits_activity: around.awaiting.contains(&id),
        own_agent: around.own.has(&id),
        resumable,
        id,
        number,
        name,
        worktree,
        repository,
        task,
        parent,
        mode,
        status,
        space_state,
        agent_state,
        agent,
        running,
        permissions: None,
        chat_modes: Vec::new(),
        progress,
        threads,
        approvals,
        unsent_since: None,
        issues,
        prs,
        unfinished: None,
    }
}

/// What `shoal resume` brings back in `space`, with what `around` holds
/// of it: its saved work, else a launch of it that failed to start.
fn resumable(space: &Space, around: &Around) -> Option<Resumable> {
    let failed_launch = || {
        (around.queued.iter())
            .any(|entry| entry.state == QueueState::Failed && entry.space() == Some(&space.id))
    };
    match around.saved.contains(&space.id) {
        true if !space.done() => Some(Resumable::Saved),
        _ if failed_launch() => Some(Resumable::FailedLaunch),
        true => Some(Resumable::Done),
        false => None,
    }
}

/// The name a repository shows: its own, or else its directory's.
fn repository_name(repository: &Repository) -> String {
    repository.name.clone().unwrap_or_else(|| {
        let directory = repository.workspaces_dir.file_name();
        directory.map_or_else(
            || repository.id.to_string(),
            |name| name.to_string_lossy().into(),
        )
    })
}

#[cfg(test)]
mod tests;
