pub mod diff;
pub mod reviewers;
pub mod thread;

use anyhow::{Context, Result, ensure};
use serde_json::Value;
use shoal_refs::CommitId;

use crate::{
    items::{
        Items,
        action::{Acted, after_post, unanswered},
        commits::CommitRequests,
        item::ItemRequests,
    },
    transport::{
        account::Account,
        api::{Request, TransportRequests},
    },
    updates::{COMMENT_KEY, Edited, posted_key},
};
use diff::{Bases, Diff, DiffRequests, Placed};
use shoal_forge_types::items::action::same_user;
use shoal_forge_types::{
    ForgeRepo,
    backends::ForgeKind,
    items::{
        item::Current,
        link::ItemKind,
        review::{NewReview, ReviewVerdict, ReviewedCommit, reviewers::Reviewer, thread::Thread},
    },
    numbers::{CommentId, PullNumber},
};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Reviews: Items {
    async fn reviewers(&self, repo: &ForgeRepo, account: &Account) -> Result<Vec<Reviewer>>;

    async fn thread(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
        comment: CommentId,
    ) -> Result<Option<Thread>>;

    fn reply(
        &self,
        repo: &ForgeRepo,
        number: PullNumber,
        thread: &Thread,
        body: &str,
    ) -> Result<Request>;

    fn resolution(
        &self,
        repo: &ForgeRepo,
        number: PullNumber,
        thread: &Thread,
        resolved: bool,
    ) -> Result<Request>;

    async fn pr_diff(&self, repo: &ForgeRepo, account: &Account, current: &Current)
    -> Result<Diff>;

    async fn check_review(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _number: PullNumber,
    ) -> Result<()> {
        Ok(())
    }

    fn review(
        &self,
        repo: &ForgeRepo,
        number: PullNumber,
        review: &PlacedReview,
    ) -> Result<Submission>;

    /// Whether a review's line comments can name a commit of the PR other
    /// than its head.
    fn reviews_earlier_commits(&self) -> bool {
        true
    }

    fn discard_draft(
        &self,
        _repo: &ForgeRepo,
        _number: PullNumber,
        _draft: &Value,
    ) -> Result<Request> {
        anyhow::bail!("{} keeps no review drafts", self.name())
    }

    async fn review_keys(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _number: PullNumber,
        _review: &PlacedReview<'_>,
        responses: &[Value],
    ) -> Result<Vec<String>> {
        Ok(responses
            .iter()
            .filter_map(|response| posted_key(COMMENT_KEY, response))
            .collect())
    }
}

#[derive(Debug)]
pub struct HeadMoved {
    pub reviewed: CommitId,
}

impl std::fmt::Display for HeadMoved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the PR's head moved past {}, so the review was not sent",
            self.reviewed
        )
    }
}

impl std::error::Error for HeadMoved {}

/// Forges take no verdict from the account that opened the PR.
#[derive(Debug)]
pub struct OwnPull {
    pub login: String,
}

impl std::fmt::Display for OwnPull {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} opened the PR, and a forge takes no approval or change request from a PR's author",
            self.login
        )
    }
}

impl std::error::Error for OwnPull {}

pub(crate) struct PlacedReview<'a> {
    pub verdict: ReviewVerdict,
    pub body: &'a str,
    pub comments: Vec<Placed<'a>>,
    pub head: Option<&'a str>,
    pub bases: Option<&'a Bases>,
}

pub(crate) struct Submission {
    pub drafts: Vec<Request>,
    pub requests: Vec<Request>,
}

impl Submission {
    pub(crate) fn posting(requests: Vec<Request>) -> Self {
        Self {
            drafts: Vec::new(),
            requests,
        }
    }

    async fn send(self, forge: &impl Exchange) -> Submitted {
        let mut drafts = Vec::new();
        for request in &self.drafts {
            match forge.exchange(request).await {
                Ok(draft) => drafts.push(draft),
                Err(error) => {
                    return Submitted::unpublished(discarded(forge, &drafts, error).await);
                }
            }
        }
        let mut responses = drafts.clone();
        for request in &self.requests {
            match forge.exchange(request).await {
                Ok(response) => responses.push(response),
                Err(error) if responses.len() == drafts.len() => {
                    let error = discarded(forge, &drafts, error).await;
                    return Submitted::unpublished(unanswered(error));
                }
                Err(error) => {
                    return Submitted {
                        responses,
                        failure: Some(error),
                        published: true,
                    };
                }
            }
        }
        Submitted {
            responses,
            failure: None,
            published: true,
        }
    }
}

pub(crate) struct Submitted {
    responses: Vec<Value>,
    failure: Option<anyhow::Error>,
    published: bool,
}

trait Exchange {
    async fn exchange(&self, request: &Request) -> Result<Value>;

    fn discard(&self, draft: &Value) -> Result<Request>;
}

struct Forge<'a> {
    repo: &'a ForgeRepo,
    account: &'a Account,
    number: PullNumber,
}

impl Exchange for Forge<'_> {
    async fn exchange(&self, request: &Request) -> Result<Value> {
        self.repo.send(self.account, request).await
    }

    fn discard(&self, draft: &Value) -> Result<Request> {
        let repo = self.repo;
        Ok(repo
            .kind()
            .discard_draft(repo, self.number, draft)?
            .repeatable())
    }
}

async fn discarded(forge: &impl Exchange, drafts: &[Value], error: anyhow::Error) -> anyhow::Error {
    for draft in drafts {
        let discarded = match forge.discard(draft) {
            Ok(request) => forge.exchange(&request).await.map(drop),
            Err(discard) => Err(discard),
        };
        if let Err(discard) = discarded {
            return error.context(format!(
                "deleting the review's drafts also failed, so some remain: {discard:#}"
            ));
        }
    }
    error
}

#[shoal_forge_derive::extension(pub SubmitRequests, pub(crate) SubmitSteps)]
impl ForgeRepo {
    pub(crate) async fn submit_review(
        &self,
        account: &Account,
        number: PullNumber,
        review: &NewReview,
    ) -> Result<Acted> {
        // GitLab publishes every draft an account has pending, so one review's
        // drafts must not be pending while another is checked or published.
        let url = self.item_url(ItemKind::Pr, number.get())?.to_string();
        let _submitting = account.memory().turns().take(url).await;
        if let Some(of) = &review.of {
            return self.submit_review_of(account, number, review, of).await;
        }
        let current = self.read(account, ItemKind::Pr, number.get()).await?;
        if let Some(reviewed) = &review.commit
            && current.head_sha.as_ref() != Some(reviewed)
        {
            return Err(HeadMoved {
                reviewed: reviewed.clone(),
            }
            .into());
        }
        self.kind().check_review(self, account, number).await?;
        let diff = if review.comments.is_empty() {
            Diff::default()
        } else {
            self.pr_diff(account, &current).await?
        };
        let placed = PlacedReview {
            verdict: review.verdict,
            body: &review.body,
            comments: diff.place(&review.comments)?,
            head: current.head_sha.as_ref().map(shoal_refs::CommitId::as_str),
            bases: diff.bases.as_ref(),
        };
        self.send_review(account, number, &placed).await
    }

    /// Submit `review` on the PR `number` as a review of `of`, one of its
    /// commits, placing its line comments on the PR's changes up to that
    /// commit. A commit the PR lacks is refused, and one behind its head
    /// where the forge places comments only on the head's diff is
    /// [`HeadMoved`].
    async fn submit_review_of(
        &self,
        account: &Account,
        number: PullNumber,
        review: &NewReview,
        of: &ReviewedCommit,
    ) -> Result<Acted> {
        let commit = &of.commit;
        let diff = Diff::of_commit(&of.patch, &of.merge_base, &of.target)?;
        let current = self.read(account, ItemKind::Pr, number.get()).await?;
        if current.head_sha.as_ref() != Some(commit) {
            let listed = self.listed_pull_commits(account, number).await?;
            ensure!(
                listed.limit.is_some() || listed.commits.iter().any(|each| each.id == *commit),
                "{} has no commit {}; push it first",
                number.selector(),
                commit.short()
            );
            if !self.kind().reviews_earlier_commits() {
                return Err(HeadMoved {
                    reviewed: commit.clone(),
                }
                .into());
            }
        }
        self.kind().check_review(self, account, number).await?;
        let placed = PlacedReview {
            verdict: review.verdict,
            body: &review.body,
            comments: diff.place(&review.comments)?,
            head: Some(commit.as_str()),
            bases: diff.bases.as_ref(),
        };
        self.send_review(account, number, &placed).await
    }

    async fn send_review(
        &self,
        account: &Account,
        number: PullNumber,
        placed: &PlacedReview<'_>,
    ) -> Result<Acted> {
        let submission = self.kind().review(self, number, placed)?;
        let forge = Forge {
            repo: self,
            account,
            number,
        };
        let submitted = submission.send(&forge).await;
        let authored = self.posted_keys(account, number, placed, &submitted).await;
        if let Some(error) = submitted.failure {
            return Err(after_post(error, submitted.published, &authored));
        }
        let item = self
            .read(account, ItemKind::Pr, number.get())
            .await
            .map_err(|error| after_post(error, true, &authored))?
            .item;
        Ok(Acted {
            item,
            authored,
            edited: Edited::default(),
        })
    }

    pub async fn verdict_head(
        &self,
        account: &Account,
        number: PullNumber,
    ) -> Result<Option<CommitId>> {
        account.require_login(self)?;
        let login = (self.kind().own_assignee(self, account).await?)
            .context("the forge did not report the account's login")?;
        let current = self.read(account, ItemKind::Pr, number.get()).await?;
        if (current.author.as_ref()).is_some_and(|author| same_user(author, &login)) {
            return Err(OwnPull { login }.into());
        }
        Ok(current.head_sha)
    }

    /// Without the keys the review is reported back like anyone else's, rather
    /// than failing a review that was posted.
    async fn posted_keys(
        &self,
        account: &Account,
        number: PullNumber,
        review: &PlacedReview<'_>,
        submitted: &Submitted,
    ) -> Vec<String> {
        if !submitted.published {
            return Vec::new();
        }
        let responses = &submitted.responses;
        let kind = self.kind();
        let keys = kind.review_keys(self, account, number, review, responses);
        keys.await.unwrap_or_default()
    }
}

impl Submitted {
    fn unpublished(failure: anyhow::Error) -> Self {
        Self {
            responses: Vec::new(),
            failure: Some(failure),
            published: false,
        }
    }
}

#[cfg(test)]
mod tests;
