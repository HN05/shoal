use anyhow::{Context as _, Result};

use crate::{
    activity::status::StatusRequests,
    items::{
        commits::CommitRequests, dependency::DependencyRequests, discussion::Views,
        merging::Merging, reaction::ReactionRequests,
    },
    transport::{account::Account, backend::Backend as _},
};
use shoal_forge_types::{
    ForgeRepo,
    activity::{
        status::PrStatus,
        view::{Details, ItemView, ListedCommits, PrDetails, Review},
    },
    capability::Capability,
    items::{item::ItemState, link::ItemKind, reference::ItemRef},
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

    /// The reviews of the PR `number` with their line comments, refused
    /// when the forge left some of them unread.
    pub async fn pr_reviews(&self, account: &Account, number: PullNumber) -> Result<Vec<Review>> {
        let mut read = Details {
            number: number.get(),
            title: String::new(),
            state: ItemState::Open,
            author: String::new(),
            created_at: String::new(),
            labels: Vec::new(),
            assignees: Vec::new(),
            milestone: None,
            body: String::new(),
            pr: None,
            comments: None,
            reviews: None,
            reactions: Vec::new(),
            dependencies: None,
        };
        let mut errors = Vec::new();
        let forge = self.kind();
        let discussion = forge.view_discussion(
            self,
            account,
            ItemKind::Pr,
            number.get(),
            &mut read,
            &mut errors,
        );
        let reviews = discussion.await?.unwrap_or_default();
        anyhow::ensure!(errors.is_empty(), "{}", errors.join("; "));
        Ok(reviews)
    }

    /// The login `account` acts as on the forge.
    pub async fn account_login(&self, account: &Account) -> Result<String> {
        let login = self.kind().own_login(self, account).await?;
        login.context("the forge did not report the account's login")
    }

    /// The login `account` acts as on the forge, none when it has no login
    /// there.
    pub async fn signed_in_login(&self, account: &Account) -> Result<Option<String>> {
        if account.authorization(self).await?.is_none() {
            return Ok(None);
        }
        self.account_login(account).await.map(Some)
    }

    /// [`Self::signed_in_login`], asking the forge only once for each
    /// account's tokens.
    pub async fn remembered_login(&self, account: &Account) -> Result<Option<String>> {
        if let Some(login) = account.memory().login(&self.host) {
            return Ok(Some(login));
        }
        let login = self.signed_in_login(account).await?;
        if let Some(login) = &login {
            account.memory().remember_login(&self.host, login);
        }
        Ok(login)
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
            read.record(pr, errors);
        }
        if comments {
            let unread = errors.len();
            let discussion = self
                .kind()
                .view_discussion(self, account, kind, number, &mut details, errors)
                .await;
            match discussion {
                Ok(Some(reviews)) => details.reviews = Some(reviews),
                Ok(None) => {}
                Err(error) => errors.push(format!("comments lookup failed: {error:#}")),
            }
            // Numbers from a partial discussion would name other posts.
            if errors.len() == unread {
                details.number_posts();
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
    commits: Result<ListedCommits>,
}

impl PrRead {
    async fn fetch(repo: &ForgeRepo, account: &Account, item: &ItemRef) -> PrRead {
        let number = PullNumber::new(item.number().get());
        let forge = repo.kind();
        let (status, behind, commits) = tokio::join!(
            repo.pr_status(account, item),
            forge.behind(repo, account, number),
            repo.listed_pull_commits(account, number),
        );
        PrRead {
            status,
            behind,
            commits,
        }
    }

    fn record(self, pr: &mut PrDetails, errors: &mut Vec<String>) {
        pr.record(self.status, errors);
        match self.behind {
            Ok(behind) => pr.behind = behind,
            Err(error) => errors.push(format!("behind lookup failed: {error:#}")),
        }
        match self.commits {
            Ok(listed) => {
                pr.commit_limit = listed.limit;
                pr.commits = Some(listed.commits);
            }
            Err(error) => errors.push(format!("commits lookup failed: {error:#}")),
        }
    }
}

#[cfg(test)]
mod tests;
