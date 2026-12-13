use anyhow::{Result, anyhow, bail};
use shoal_forge_types::ci::JobState;
use shoal_forge_types::ci::run_view::{JobRef, RunJob};
use shoal_forge_types::items::link::LinkKind;
use shoal_forge_types::items::reference::{ItemInput, ItemRef};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::protocol::{
    BranchMethod, CiMethod, ConfigMethod, ConfigTarget, DiffMethod, ItemContext, ItemMethod,
    RepoTarget,
};
use shoal_protocol::sections::{Content, DiffPage};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Section;

use super::super::super::{Manager, scope::Caller};
use super::space_sections::DIFF_FILES;
use super::{SectionPage, config_files, confined};
use crate::protocol::Operation;

/// The reads of the sections a repository, a PR or a CI run holds, which
/// this machine reads from the forge of a repository it registers.
pub(super) struct ForgeReads<'a> {
    manager: &'a Manager,
    caller: &'a Caller,
    /// The registered repository, or why this machine reads none for the
    /// item, which a section read reports.
    repository: Result<RepositoryId, String>,
    item: Option<ItemRef>,
}

impl<'a> ForgeReads<'a> {
    pub(super) fn repository(manager: &'a Manager, caller: &'a Caller, id: RepositoryId) -> Self {
        Self {
            manager,
            caller,
            repository: Ok(id),
            item: None,
        }
    }

    /// An item's repository is the one registered here that it belongs to.
    pub(super) async fn item(
        manager: &'a Manager,
        caller: &'a Caller,
        url: ItemRef,
    ) -> Result<Self> {
        let registered = shoal_resolver::daemon::Repositories::registered(manager).await?;
        let repository = (registered.members.into_iter())
            .filter(|registered| registered.here)
            .find(|registered| {
                (registered.origin.as_deref()).is_some_and(|origin| url.in_remote(origin))
            })
            .map(|registered| registered.repository.id)
            .ok_or_else(|| format!("{url} is of no repository registered on this machine"));
        Ok(Self {
            manager,
            caller,
            repository,
            item: Some(url),
        })
    }

    pub(super) async fn section(&self, section: Section, page: &SectionPage) -> Result<Content> {
        let repository = self.repository.clone().map_err(|why| anyhow!(why))?;
        let target = self.target(&repository).await?;
        let Some(url) = &self.item else {
            return self.repository_section(section, repository, target).await;
        };
        let (manager, caller) = (self.manager, self.caller);
        let links = &manager.links;
        let input = || ItemInput::Url(url.clone());
        match (url.kind(), section) {
            (LinkKind::Pr, Section::Diff | Section::Commit) => {
                let read = DiffMethod::PullDiff {
                    target,
                    item: Some(input()),
                };
                let Operation::Diff(DiffMethod::PullDiff { target, item }) =
                    confined(manager, caller, read).await?
                else {
                    bail!("the PR's read changed its kind");
                };
                if section == Section::Commit {
                    let commits = links.pull_commits(manager, &target, item, caller);
                    return Ok(Content::Commit(commits.await?));
                }
                let diff = links.pull_diff(manager, &target, item, caller);
                let patch = String::from_utf8_lossy(&diff.await?).into_owned();
                let limit = page.limit.map_or(DIFF_FILES, |limit| limit as usize);
                let page = DiffPage::of(&patch, page.after.as_deref(), limit);
                Ok(Content::Diff(Box::new(page)))
            }
            (LinkKind::Ci, Section::Job) => Ok(Content::Job {
                jobs: self.run_jobs(target, input()).await?.1,
            }),
            (LinkKind::Ci, Section::Usage) => Ok(Content::RunUsage {
                jobs: self.run_jobs(target, input()).await?.1,
            }),
            (LinkKind::Ci, Section::Log) => {
                let ((target, run), jobs) = self.run_jobs(target, input()).await?;
                self.failed_logs(&target, run, jobs).await
            }
            (_, section) => bail!("{url} holds no {section}"),
        }
    }

    /// Where the forge reads go: the user's from the registered checkout,
    /// and a scoped caller's from its own space, as its item reads require.
    /// Another repository than its own is named by its URL, as `--repo` names
    /// one, while an item's URL names its repository itself.
    async fn target(&self, repository: &RepositoryId) -> Result<RepoTarget> {
        let caller = &self.caller.space_id;
        if caller.is_root() {
            return Ok(RepoTarget::from(ItemContext::Checkout(repository.clone())));
        }
        let own = self.manager.spaces.find_space(caller).await?;
        let own = own
            .as_ref()
            .and_then(|space| space.repository_id().cloned());
        let space = SpaceSelector::id(caller);
        Ok(match own {
            // A chat without a repository acts in the checkout it names.
            None => RepoTarget::from(ItemContext::Space {
                space,
                repository: Some(repository.clone()),
            }),
            Some(own) if &own == repository => RepoTarget::from(ItemContext::space(space)),
            Some(_) => RepoTarget {
                context: Some(ItemContext::space(space)),
                repository: Some(self.origin(repository).await?),
            },
        })
    }

    async fn origin(&self, repository: &RepositoryId) -> Result<String> {
        let registered = shoal_resolver::daemon::Repositories::registered(self.manager).await?;
        (registered.members.into_iter())
            .find(|registered| &registered.repository.id == repository)
            .and_then(|registered| registered.origin)
            .ok_or_else(|| anyhow!("repository {repository} names no remote to read its forge by"))
    }

    async fn repository_section(
        &self,
        section: Section,
        repository: RepositoryId,
        target: RepoTarget,
    ) -> Result<Content> {
        let (manager, caller) = (self.manager, self.caller);
        match section {
            Section::Config => {
                let id = shoal_protocol::repository::Selector::Id(repository);
                let read = ConfigMethod::ConfigFiles {
                    target: ConfigTarget::Repository(id),
                };
                let Operation::Config(ConfigMethod::ConfigFiles { target }) =
                    confined(manager, caller, read).await?
                else {
                    bail!("the config files' read changed its kind");
                };
                let files = manager.repositories.config_files_for(manager, target);
                Ok(config_files(manager, files.await?))
            }
            Section::Label => {
                let Operation::Item(ItemMethod::Labels { target }) =
                    confined(manager, caller, ItemMethod::Labels { target }).await?
                else {
                    bail!("the labels' read changed its kind");
                };
                Ok(Content::Label {
                    labels: manager.links.labels(manager, &target, caller).await?,
                })
            }
            Section::Branch => {
                let read = BranchMethod::ListForgeBranches {
                    target,
                    merged: None,
                };
                let Operation::Branch(BranchMethod::ListForgeBranches { target, merged }) =
                    confined(manager, caller, read).await?
                else {
                    bail!("the branches' read changed its kind");
                };
                let branches = manager
                    .links
                    .list_branches(manager, &target, merged, caller);
                Ok(Content::Branch {
                    branches: branches.await?,
                })
            }
            section @ (Section::Progress
            | Section::Blocker
            | Section::Log
            | Section::Diff
            | Section::Conflict
            | Section::Edit
            | Section::Checkpoint
            | Section::File
            | Section::Lease
            | Section::Session
            | Section::Usage
            | Section::Permission
            | Section::Cleanup
            | Section::Queue
            | Section::Commit
            | Section::Job
            | Section::Code) => bail!("a repository holds no {section}"),
        }
    }

    /// The jobs of the CI run `run`, with the target and run the caller's
    /// scope confined them to.
    async fn run_jobs(
        &self,
        target: RepoTarget,
        run: ItemInput,
    ) -> Result<((RepoTarget, ItemInput), Vec<RunJob>)> {
        let (manager, caller) = (self.manager, self.caller);
        let read = CiMethod::CiRunJobs { target, run };
        let Operation::Ci(CiMethod::CiRunJobs { target, run }) =
            confined(manager, caller, read).await?
        else {
            bail!("the run's read changed its kind");
        };
        let jobs = manager
            .links
            .ci_run_jobs(manager, &target, run.clone(), caller);
        let jobs = jobs.await?;
        Ok(((target, run), jobs))
    }

    /// The log tail of each of the run's failed `jobs`.
    async fn failed_logs(
        &self,
        target: &RepoTarget,
        run: ItemInput,
        jobs: Vec<RunJob>,
    ) -> Result<Content> {
        let (manager, caller) = (self.manager, self.caller);
        let mut logs = Vec::new();
        for job in jobs {
            let failed =
                job.state == JobState::Failed || job.result.is_some_and(|result| result.failed());
            if !failed {
                continue;
            }
            let job = JobRef::Id(job.id);
            let log = manager
                .links
                .ci_run_job_log(manager, target, run.clone(), job, caller);
            logs.push(log.await?.tail());
        }
        Ok(Content::RunLog { logs })
    }
}

#[cfg(test)]
mod tests;
