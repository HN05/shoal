use anyhow::Result;

use crate::{
    activity::status::StatusRequests,
    items::{
        Items, commits::CommitRequests, dependency::DependencyRequests, discussion::Views,
        merging::Merging, reaction::ReactionRequests,
    },
    transport::account::Account,
};
use shoal_forge_types::{
    ForgeRepo,
    activity::{
        status::PrStatus,
        view::{Details, ItemView, PrCommit, PrDetails},
    },
    backends::ForgeKind,
    capability::Capability,
    items::{link::ItemKind, reference::ItemRef},
    numbers::{IssueNumber, PullNumber},
};

#[shoal_forge_derive::extension(pub ViewRequests, pub(crate) ViewSteps)]
impl ForgeRepo {
    pub async fn view(
        &self,
        account: &Account,
        kind: ItemKind,
        item: &ItemRef,
        comments: bool,
    ) -> ItemView {
        let mut errors = Vec::new();
        let details = match self
            .details(account, kind, item, comments, &mut errors)
            .await
        {
            Ok(details) => Some(details),
            Err(error) => {
                errors.insert(0, format!("{error:#}"));
                None
            }
        };
        ItemView {
            url: item.clone(),
            kind,
            details,
            check_logs: Vec::new(),
            errors,
        }
    }

    async fn details(
        &self,
        account: &Account,
        kind: ItemKind,
        item: &ItemRef,
        comments: bool,
        errors: &mut Vec<String>,
    ) -> Result<Details> {
        item.belongs_to(self)?;
        let number = item.number().get();
        let forge = self.kind();
        let content = forge.view_details(self, account, kind, number, comments);
        let pr_read = async {
            match kind {
                ItemKind::Pr => Some(PrRead::fetch(self, account, item).await),
                ItemKind::Issue => None,
            }
        };
        let dependencies = async {
            match kind {
                ItemKind::Issue => {
                    let number = IssueNumber::new(number);
                    Some(self.issue_dependents(account, number).await)
                }
                ItemKind::Pr => None,
            }
        };
        let (content, pr_read, dependencies) = tokio::join!(content, pr_read, dependencies);
        let mut details = content?;
        match dependencies {
            Some(Ok(dependencies)) => details.dependencies = dependencies,
            Some(Err(error)) => errors.push(format!("dependencies lookup failed: {error:#}")),
            None => {}
        }
        if let (Some(pr), Some(read)) = (&mut details.pr, pr_read) {
            read.record(forge, pr, errors);
        }
        if comments {
            let discussion = self
                .kind()
                .view_discussion(self, account, kind, number, &mut details, errors)
                .await;
            match discussion {
                Ok(Some(reviews)) => details.reviews = Some(reviews),
                Ok(None) => {}
                Err(error) => errors.push(format!("comments lookup failed: {error:#}")),
            }
            if self.supports(Capability::Reactions)
                && let Err(error) = self.view_reactions(account, kind, &mut details).await
            {
                errors.push(format!("reactions lookup failed: {error:#}"));
            }
        }
        Ok(details)
    }
}

struct PrRead {
    status: PrStatus,
    behind: Result<Option<u64>>,
    commits: Result<Vec<PrCommit>>,
}

impl PrRead {
    async fn fetch(repo: &ForgeRepo, account: &Account, item: &ItemRef) -> PrRead {
        let number = PullNumber::new(item.number().get());
        let forge = repo.kind();
        let (status, behind, commits) = tokio::join!(
            repo.pr_status(account, item),
            forge.behind(repo, account, number),
            repo.pull_commits(account, number),
        );
        PrRead {
            status,
            behind,
            commits,
        }
    }

    fn record(self, forge: ForgeKind, pr: &mut PrDetails, errors: &mut Vec<String>) {
        pr.record(self.status, errors);
        match self.behind {
            Ok(behind) => pr.behind = behind,
            Err(error) => errors.push(format!("behind lookup failed: {error:#}")),
        }
        match self.commits {
            Ok(mut commits) => {
                if forge.pull_commits_newest_first() {
                    commits.reverse();
                }
                pr.commit_limit = forge
                    .pull_commit_limit()
                    .filter(|&limit| commits.len() == limit);
                pr.commits = Some(commits);
            }
            Err(error) => errors.push(format!("commits lookup failed: {error:#}")),
        }
    }
}

#[cfg(test)]
mod tests;
