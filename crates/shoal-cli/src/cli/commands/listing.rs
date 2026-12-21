use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::directory::{Listed, RepositoryOrigin};
use std::collections::HashSet;

use crate::{
    cli::{context::Context, list_status::ListStatus, ui},
    model::{MachineEntry, PooledEntry, QueueEntry, RunningBuild, Space, Workspace},
};

/// No statuses keeps every status.
#[cfg_attr(test, derive(Default))]
pub(super) struct ListFilter {
    repository: Option<RepositoryId>,
    /// The origin of the filter's repository, which tells it on the other
    /// machines.
    origin: Option<String>,
    statuses: Vec<ListStatus>,
}

impl ListFilter {
    #[cfg(test)]
    pub(super) fn of_statuses(statuses: Vec<ListStatus>) -> Self {
        Self {
            statuses,
            ..Self::default()
        }
    }

    pub(super) async fn resolve(
        ctx: &Context,
        repository: Option<String>,
        statuses: Vec<ListStatus>,
    ) -> Result<Self> {
        let (repository, origin) = match repository {
            Some(selector) => {
                let repos = crate::client::repositories::list(&ctx.paths).await?;
                let selector = ui::named_repository(ctx, selector).await?;
                let repository =
                    crate::repository::select(&repos, selector, &crate::cli::checkouts::origins())
                        .await?;
                // A checkout whose origin cannot be read matches no other
                // machine's spaces, as their machines report them.
                let origin = (crate::cli::checkouts::origins()
                    .identity(&repository.source)
                    .await)
                    .ok()
                    .flatten();
                (Some(repository.id.clone()), origin)
            }
            None => (None, None),
        };
        Ok(Self {
            repository,
            origin,
            statuses,
        })
    }

    /// `shown` are the statuses the workspace's row shows, one of which
    /// the status filter must keep.
    pub(super) fn keeps_workspace(&self, workspace: &Workspace, shown: &[ListStatus]) -> bool {
        self.keeps_repository(workspace.repository_id())
            && shown.iter().any(|status| self.keeps_status(*status))
    }

    pub(super) fn keeps_entry(&self, entry: &QueueEntry) -> bool {
        self.keeps_space_repository(entry.repository_id.as_ref())
            && self.keeps_status(ListStatus::of_entry(entry))
    }

    /// An agent queued in one of the `listed` spaces, whose row names it, or
    /// one the filters keep by its own status, which lists in a row of its
    /// own. Every caller sees every entry.
    pub(super) fn keeps_listed_entry(&self, entry: &QueueEntry, listed: &HashSet<SpaceId>) -> bool {
        entry.space().is_some_and(|id| listed.contains(id)) || self.keeps_entry(entry)
    }

    pub(super) fn keeps_remote(&self, remote: &Listed) -> bool {
        self.keeps_origin(remote.space.repository.as_ref())
            && self.keeps_status(remote.space.status)
    }

    /// An entry of any machine's queue: one of another machine's, whose
    /// repository ID is that machine's own, by its repository's origin.
    pub(super) fn keeps_machine_entry(&self, listed: &MachineEntry) -> bool {
        match listed.here {
            true => self.keeps_entry(&listed.entry),
            false => {
                self.keeps_origin(listed.repository.as_ref())
                    && self.keeps_status(ListStatus::of_entry(&listed.entry))
            }
        }
    }

    /// A command, seed build or CI job by its repository: another
    /// machine's, whose repository ID is that machine's own, by its
    /// repository's origin.
    pub(super) fn keeps_running(&self, build: &RunningBuild) -> bool {
        match build.elsewhere() {
            true => self.keeps_origin(build.repository.as_ref()),
            false => self.keeps_space_repository(Some(&build.repository_id)),
        }
    }

    /// A start that waits in the hub's pool, which no machine runs, by its
    /// repository's origin.
    pub(super) fn keeps_pooled(&self, pooled: &PooledEntry) -> bool {
        self.keeps_origin(pooled.repository.as_ref()) && self.keeps_status(ListStatus::Queued)
    }

    fn keeps_origin(&self, repository: Option<&RepositoryOrigin>) -> bool {
        let origin = repository.and_then(|repository| repository.origin.as_ref());
        match &self.repository {
            Some(_) => origin.is_some() && origin == self.origin.as_ref(),
            None => true,
        }
    }

    /// A chat without a repository is in none, which a repository filter
    /// leaves out.
    /// `shown` are the statuses the chat's row shows, one of which the
    /// status filter must keep.
    pub(super) fn keeps_chat(&self, chat: &Space, shown: &[ListStatus]) -> bool {
        self.keeps_space_repository(chat.repository_id())
            && shown.iter().any(|status| self.keeps_status(*status))
    }

    /// Whether the repository filter keeps a space of `repository`, or one
    /// without a repository, which only no filter keeps.
    fn keeps_space_repository(&self, repository: Option<&RepositoryId>) -> bool {
        match repository {
            Some(id) => self.keeps_repository(id),
            None => self.repository.is_none(),
        }
    }

    /// An item of `repository_id` without a workspace, such as an issue
    /// proposal that outlived it: kept by the repository filter, but never
    /// by a status filter, since it has no workspace status.
    pub(super) fn keeps_detached(&self, repository_id: &RepositoryId) -> bool {
        self.keeps_repository(repository_id) && self.statuses.is_empty()
    }

    /// An item of the daemon itself, which belongs to no repository and has
    /// no workspace status.
    pub(super) fn keeps_daemon(&self) -> bool {
        self.repository.is_none() && self.statuses.is_empty()
    }

    fn keeps_repository(&self, repository_id: &RepositoryId) -> bool {
        self.repository
            .as_ref()
            .is_none_or(|id| id == repository_id)
    }

    fn keeps_status(&self, status: ListStatus) -> bool {
        self.statuses.is_empty() || self.statuses.contains(&status)
    }
}

mod machine;

pub(super) use machine::MachineFilter;

#[cfg(test)]
mod tests;
