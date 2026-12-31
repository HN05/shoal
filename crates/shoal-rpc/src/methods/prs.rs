//! PR changes an issue has no counterpart of, each acting as
//! `shoal/items/close` does.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, forge_reads, items};
use shoal_protocol::{
    forge::items::{
        action::{Action, UpdateMethod},
        item::Item,
        link::ItemKind,
        review::{LineComment, NewReview, ReviewVerdict, reviewers::Reviewer, thread::Thread},
    },
    protocol::ErrorCode,
    space_names::SpaceSelector,
};

pub mod opening;

use super::items::{Acted, issue_or_pr};
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// The PR `text` names, as [`issue_or_pr`] finds it; an issue fails with
/// `invalid_target`.
async fn pull<D: Daemon>(
    context: &Context<D>,
    text: &str,
    space: Option<SpaceSelector>,
    repository: Option<String>,
) -> anyhow::Result<Acted> {
    let acted = issue_or_pr(context, text, space, repository).await?;
    if acted.kind != ItemKind::Pr {
        let message = format!("{text} names an issue, where a PR belongs");
        return Err(current::invalid(message));
    }
    Ok(acted)
}

fn merge() -> UpdateMethod {
    UpdateMethod::Merge
}

/// Bring a PR's branch up to date with its base by `method`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Update {
    /// The PR's URL, its selector such as `pr12`, or `pr.` for the PR of
    /// the client's working directory.
    pub item: String,
    #[serde(default = "merge")]
    pub method: UpdateMethod,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Update {
    const NAME: &'static str = "shoal/prs/update";
    const CLIENT: Option<&'static str> = Some("shoal_client::items::act");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("item");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Item;
}

impl Method for Update {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Item> {
        let acted = pull(context, &self.item, self.space, self.repository).await?;
        let action = Action::Update {
            method: self.method,
        };
        (items::act(acted.target, acted.kind, Some(acted.item), action))
            .send(&context.daemon)
            .await
    }
}

fn comment() -> ReviewVerdict {
    ReviewVerdict::Comment
}

/// Submit a forge review of a PR: `verdict`, `body` and `comments` on its
/// lines.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Review {
    pub item: String,
    #[serde(default = "comment")]
    pub verdict: ReviewVerdict,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub comments: Vec<LineComment>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Review {
    const NAME: &'static str = "shoal/prs/review";
    const CLIENT: Option<&'static str> = Some("shoal_client::items::act");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("item");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Item;
}

impl Method for Review {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Item> {
        let acted = pull(context, &self.item, self.space, self.repository).await?;
        let action = Action::Review(NewReview {
            verdict: self.verdict,
            body: self.body,
            comments: self.comments,
            commit: None,
            of: None,
        });
        (items::act(acted.target, acted.kind, Some(acted.item), action))
            .send(&context.daemon)
            .await
    }
}

/// The users and teams a PR can ask for a review.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reviewers {
    pub item: String,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Reviewers {
    const NAME: &'static str = "shoal/prs/reviewers";
    const CLIENT: Option<&'static str> = Some("shoal_client::forge_reads::reviewers");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("item");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<Reviewer>;
}

impl Method for Reviewers {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Reviewer>> {
        let acted = pull(context, &self.item, self.space, self.repository).await?;
        (forge_reads::reviewers(acted.target, Some(acted.item)))
            .send(&context.daemon)
            .await
    }
}

/// The review thread of a PR's post numbered `post`, as `postN` names it:
/// its first comment, how many replies it has and whether it is resolved.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewThread {
    /// The PR's URL, its selector such as `pr12`, or `pr.` for the PR of
    /// the client's working directory.
    pub item: String,
    pub post: u32,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for ReviewThread {
    const NAME: &'static str = "shoal/prs/review_thread";
    const CLIENT: Option<&'static str> = Some("shoal_client::forge_reads::review_thread");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("item");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Thread;
}

impl Method for ReviewThread {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Thread> {
        let acted = pull(context, &self.item, self.space, self.repository).await?;
        (forge_reads::review_thread(acted.target, Some(acted.item), self.post))
            .send(&context.daemon)
            .await
    }
}
