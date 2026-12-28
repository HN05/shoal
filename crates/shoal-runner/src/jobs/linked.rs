//! Links change after a job is queued, so whatever reads the spaces a job is
//! for links it again first.
use std::collections::HashMap;

use anyhow::Result;
use shoal_forge_types::{
    ForgeRepo,
    ci::runner::{JobRun, Trigger, WaitingJob},
    items::reference::ItemRef,
    numbers::PullNumber,
};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::model::{QueuedJob, Space, SpaceLinks};

use crate::{Runner, daemon::Daemon, log};

impl Runner {
    pub async fn link_job(
        &self,
        daemon: &dyn Daemon,
        forge: &ForgeRepo,
        repository_id: &RepositoryId,
        job: WaitingJob,
        run: JobRun,
    ) -> Result<QueuedJob> {
        let spaces = daemon.spaces().present_spaces().await?;
        let space_ids = run_spaces(&spaces, forge, repository_id, &run);
        Ok(QueuedJob {
            job,
            run,
            space_ids,
            default_branch: false,
            lower_bound: None,
        })
    }

    pub async fn waiting_job_spaces(
        &self,
        daemon: &dyn Daemon,
    ) -> Result<HashMap<QueueEntryId, Vec<SpaceId>>> {
        let records = self.records.clone();
        let waiting = records.queue().waiting_jobs(&self.store.state());
        let mut linked = HashMap::new();
        if waiting.is_empty() {
            return Ok(linked);
        }
        let spaces = daemon.spaces().present_spaces().await?;
        for (id, repository, mut job) in waiting {
            self.relink_job(&spaces, &repository, &mut job).await;
            linked.insert(id, job.space_ids);
        }
        Ok(linked)
    }

    /// A job whose run names no forge Shoal can resolve keeps the spaces it
    /// had.
    pub async fn relink_job(
        &self,
        spaces: &[Space],
        repository_id: &RepositoryId,
        job: &mut QueuedJob,
    ) {
        match self.forges.item_forge(&job.run.url).await {
            Ok(forge) => job.space_ids = run_spaces(spaces, &forge, repository_id, &job.run),
            Err(error) => log!("runner: {}: {error:#}", job.job.name),
        }
    }
}

fn run_spaces(
    spaces: &[Space],
    forge: &ForgeRepo,
    repository_id: &RepositoryId,
    run: &JobRun,
) -> Vec<SpaceId> {
    let own: Vec<_> = (spaces.iter())
        .filter(|space| (space.repository_id()).is_none_or(|id| id == repository_id))
        .collect();
    let following = following(own, forge, repository_id, (&run.url, &run.trigger));
    following.into_iter().map(|(space, _)| space).collect()
}

/// Each of `spaces`, whatever its repository, that follows the run `url`,
/// which `trigger` started in the repository, with what it follows it by: the
/// URL of the run or of its PR, or its own branch of that repository. A merged
/// workspace links its merge's runs on the default branch.
pub(super) fn following<'s>(
    spaces: impl IntoIterator<Item = &'s Space>,
    forge: &ForgeRepo,
    repository_id: &RepositoryId,
    (url, trigger): (&ItemRef, &Trigger),
) -> Vec<(SpaceId, String)> {
    let by = |space: &Space| {
        linked_run(&space.links, url).or_else(|| match trigger {
            Trigger::Pull { number } => linked_pull(forge, &space.links, *number),
            Trigger::Branch(branch) => (space.worktree())
                .filter(|_| space.repository_id() == Some(repository_id))
                .and_then(|worktree| worktree.branch())
                .filter(|own| own.as_str() == branch.as_str())
                .map(ToString::to_string),
            Trigger::Other => None,
        })
    };
    (spaces.into_iter())
        .filter_map(|space| Some((space.id.clone(), by(space)?)))
        .collect()
}

/// Each of `spaces` that links the run `url`, as [`following`] gives it, where
/// nothing says what started the run.
pub(super) fn linking(spaces: &[Space], url: &ItemRef) -> Vec<(SpaceId, String)> {
    (spaces.iter())
        .filter_map(|space| Some((space.id.clone(), linked_run(&space.links, url)?)))
        .collect()
}

fn linked_run(links: &SpaceLinks, run: &ItemRef) -> Option<String> {
    let linked = links.items().iter().any(|item| item.url == *run);
    linked.then(|| run.to_string())
}

fn linked_pull(forge: &ForgeRepo, links: &SpaceLinks, number: PullNumber) -> Option<String> {
    (links.prs.iter().map(|pr| &pr.url))
        .find(|url| url.repository() == forge && url.pull().is_ok_and(|linked| linked == number))
        .map(ToString::to_string)
}

#[cfg(test)]
mod tests;
