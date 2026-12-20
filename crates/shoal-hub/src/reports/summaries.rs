use crate::log;
use std::{
    collections::{BTreeSet, HashMap},
    time::Duration,
};

use tokio::time::Instant;

use anyhow::Result;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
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

/// Origins are read again only this often, so a changed origin reaches the hub without a Git read
/// on every change.
const ORIGIN_FRESH: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
pub(super) struct Origins {
    read: HashMap<RepositoryId, (Option<String>, Instant)>,
    /// The repositories whose origin a read found changed since the last
    /// [`Self::take_changed`].
    changed: BTreeSet<RepositoryId>,
}

impl Origins {
    pub(super) async fn of(&mut self, repository: &Repository) -> RepositoryOrigin {
        let url = match self.read.get(&repository.id) {
            Some((url, read)) if read.elapsed() < ORIGIN_FRESH => url.clone(),
            before => {
                let before = before.map(|(url, _)| url.clone());
                // A checkout whose origin cannot be read matches no other
                // machine's.
                let read = shoal_git::origins().source_url(&repository.source).await;
                let url = read.unwrap_or_default();
                if before.is_some_and(|before| before != url) {
                    self.changed.insert(repository.id.clone());
                }
                let entry = (url.clone(), Instant::now());
                self.read.insert(repository.id.clone(), entry);
                url
            }
        };
        RepositoryOrigin {
            origin: url.as_deref().map(shoal_protocol::repository::url_key),
            url,
            name: repository_name(repository),
        }
    }

    pub(super) fn take_changed(&mut self) -> BTreeSet<RepositoryId> {
        std::mem::take(&mut self.changed)
    }
}

/// A space's summary, with the repository it belongs to here.
pub(super) struct Derived {
    pub summary: SpaceSummary,
    pub repository: Option<RepositoryId>,
}

impl Hub {
    /// The summaries of the spaces `among` names, or of every space, each
    /// naming its repository's origin as `origins` reads it. These origins
    /// are apart from the registrations', so a registration read before its
    /// checkout had an origin keeps no space's summary from naming it.
    pub(super) async fn space_summaries(
        &self,
        daemon: &dyn Daemon,
        origins: &mut Origins,
        among: Option<&BTreeSet<SpaceId>>,
    ) -> Result<Vec<Derived>> {
        let facts = daemon.summaries().space_facts(among).await?;
        let repositories = daemon.registrations().repositories().await?;
        // Other machines read them, where their files' paths name nothing.
        let machine = self.machine_name(daemon).await;
        let state = self.store.state();
        let mut summaries = Vec::new();
        for facts in facts {
            let repository = facts.space.repository_id().cloned();
            let registered = (repository.as_ref())
                .and_then(|id| repositories.iter().find(|registered| &registered.id == id));
            let origin = match registered {
                Some(registered) => Some(origins.of(registered).await),
                None => None,
            };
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
            summaries.push(Derived {
                summary,
                repository,
            });
        }
        Ok(summaries)
    }
}

impl Hub {
    pub(super) async fn registrations(
        &self,
        daemon: &dyn Daemon,
        origins: &mut Origins,
    ) -> Result<Vec<RegisteredRepository>> {
        let mut repositories = daemon.registrations().repositories().await?;
        // The hub numbers new ones in this order, by the numbers they took
        // here.
        repositories.sort_by_key(|repository| repository.number);
        let mut registered = Vec::new();
        for repository in repositories {
            registered.push(RegisteredRepository {
                repository: origins.of(&repository).await,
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
        own_agent,
        agent,
        queued,
        unfinished,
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
    let status = match space.into_workspace() {
        Ok(workspace) => ListStatus::of_queued(&workspace, &queued),
        Err(chat) => ListStatus::of_queued(&chat, &queued),
    };
    let threads = numbered_by(threads, &id, machine);
    SpaceSummary {
        stoppable,
        works,
        awaits_activity,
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
