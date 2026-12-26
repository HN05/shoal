use crate::log;
use std::collections::BTreeSet;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    config::permissions::Permissions,
    hub::directory::{RegisteredRepository, RepositoryOrigin, Resumable, SpaceSummary},
    list_status::ListStatus,
    model::{QueueEntry, Repository, Space},
    state::QueueState,
    threads::Thread,
};

use crate::{
    Hub,
    daemon::{Daemon, SpaceFacts},
};

/// `repository`'s origin as its record holds it, which the repositories'
/// pass reads from its checkout.
pub(super) fn origin_of(repository: &Repository) -> RepositoryOrigin {
    RepositoryOrigin {
        origin: repository.origin_key(),
        url: repository.origin.clone(),
        name: repository_name(repository),
    }
}

impl Hub {
    /// The summaries of the spaces `among` names, or of every space, each
    /// naming its repository's origin.
    pub(super) async fn space_summaries(
        &self,
        daemon: &dyn Daemon,
        among: Option<&BTreeSet<SpaceId>>,
    ) -> Result<Vec<SpaceSummary>> {
        let facts = daemon.summaries().space_facts(among).await?;
        let repositories = daemon.registrations().repositories().await?;
        // Other machines read them, where their files' paths name nothing.
        let machine = self.machine_name(daemon).await;
        let state = self.store.state();
        let mut summaries = Vec::new();
        for facts in facts {
            let registered = (facts.space.repository_id())
                .and_then(|id| repositories.iter().find(|registered| &registered.id == id));
            let origin = registered.map(origin_of);
            let permissions = self.reported_permissions(daemon, &facts.space).await;
            let chat_modes = daemon
                .permissions()
                .chat_modes(&facts.space)
                .await
                .unwrap_or_default();
            let mut summary = summary(facts, origin, &machine);
            summary.permissions = permissions;
            summary.chat_modes = chat_modes;
            summary.unsent_since = self.unsent_since(&state, &summary.id)?;
            summaries.push(summary);
        }
        Ok(summaries)
    }
}

impl Hub {
    pub(super) async fn registrations(
        &self,
        daemon: &dyn Daemon,
    ) -> Result<Vec<RegisteredRepository>> {
        let mut repositories = daemon.registrations().repositories().await?;
        // The hub numbers new ones in this order, by the numbers they took
        // here.
        repositories.sort_by_key(|repository| repository.number);
        let mut registered = Vec::new();
        for repository in repositories {
            registered.push(RegisteredRepository {
                repository: origin_of(&repository),
                shared: repository.shared_url.is_some(),
                number: repository.number,
                id: repository.id,
            });
        }
        Ok(registered)
    }

    async fn reported_permissions(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
    ) -> Option<Permissions> {
        let repository = space.repository_id();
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

/// The threads among `threads` that the space `id` numbers, each with the
/// number that space gives it, so that another machine resolves the
/// space's selectors for them. Only a pending review's writer's side reads
/// its comments, which another machine cannot check.
fn numbered_by(threads: Vec<Thread>, id: &SpaceId, machine: &str) -> Vec<Thread> {
    (threads.into_iter())
        .filter(|thread| !thread.held)
        .filter(|thread| thread.space_id == *id || thread.number_of(id).is_some())
        .map(|thread| {
            let mut thread = thread.read_by(Some(id));
            thread.files_kept_on(machine);
            thread
        })
        .collect()
}

fn summary(facts: SpaceFacts, repository: Option<RepositoryOrigin>, machine: &str) -> SpaceSummary {
    let SpaceFacts {
        space,
        parent,
        saved,
        threads,
        approvals,
        running,
        stoppable,
        works,
        awaits_activity,
        watches,
        own_agent,
        agent,
        queued,
        builds,
        unfinished,
        priority,
    } = facts;
    let worktree = space.space_ref().worktree;
    let (id, number, name) = (space.id.clone(), space.number, space.name.clone());
    let (mode, progress, task) = (space.mode.clone(), space.progress.clone(), space.task());
    let hidden = space.hidden;
    let space_state = Some(space.space_state.clone());
    let resumable = resumable(&space, saved, &queued);
    let planning = if mode == Some(shoal_protocol::config::modes::ModeName::PLAN)
        && space.space_state.work.done.is_none()
    {
        space.links.subject.clone()
    } else {
        None
    };
    let items = (space.links.owned().into_iter())
        .filter(|item| item.url.kind().item().is_some())
        .collect();
    let status = ListStatus::of_queued_or_running(&space, &queued, &builds);
    let threads = numbered_by(threads, &id, machine);
    SpaceSummary {
        labels: space.labels,
        stoppable,
        works,
        awaits_activity,
        watches,
        own_agent,
        resumable,
        id,
        number,
        name,
        worktree,
        repository,
        task,
        hidden,
        parent,
        mode,
        status,
        space_state,
        agent,
        running,
        permissions: None,
        chat_modes: Vec::new(),
        progress,
        threads,
        approvals,
        unsent_since: None,
        planning,
        items,
        unfinished: unfinished.map(Box::new),
        priority,
        pooled: false,
    }
}

fn resumable(space: &Space, saved: bool, queued: &[QueueEntry]) -> Option<Resumable> {
    let failed_launch = || {
        (queued.iter())
            .any(|entry| entry.state == QueueState::Failed && entry.space() == Some(&space.id))
    };
    match saved {
        true if !space.done() => Some(Resumable::Saved),
        _ if failed_launch() => Some(Resumable::FailedLaunch),
        true => Some(Resumable::Done),
        false => None,
    }
}

pub(crate) fn repository_name(repository: &Repository) -> String {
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
