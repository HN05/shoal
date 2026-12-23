use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, items};
use shoal_protocol::{
    forge::items::{
        action::{Action, Edit as Changes, MilestoneChange},
        attach::Attachment,
        item::Item,
        reaction::ReactionChange,
    },
    protocol::ErrorCode,
    space_names::SpaceSelector,
};

use shoal_refs::BranchName;

use super::issue_or_pr;
use crate::{
    declaration::{Declaration, Effect, Method},
    files,
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// Close an issue or PR. The request acts through the space `space`, else
/// the one the client's working directory is in; `repository` names
/// another repository: a registered one by its selector, such as `r3`, or
/// any by OWNER/NAME or a URL.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Close {
    /// The item's URL, its selector such as `pr12` or `r3/i42`, or `pr.`
    /// for the PR of the client's working directory. A selector without
    /// its repository names an item of the repository the request acts in.
    pub item: String,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Close {
    const NAME: &'static str = "shoal/items/close";
    const CLIENT: Option<&'static str> = Some("shoal_client::items::act");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("item");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Item;
}

impl Method for Close {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Item> {
        let acted = issue_or_pr(context, &self.item, self.space, self.repository).await?;
        (items::act(acted.target, acted.kind, Some(acted.item), Action::Close))
            .send(&context.daemon)
            .await
    }
}

/// Reopen an issue or PR, acting as `shoal/items/close` does.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reopen {
    pub item: String,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Reopen {
    const NAME: &'static str = "shoal/items/reopen";
    const CLIENT: Option<&'static str> = Some("shoal_client::items::act");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("item");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Item;
}

impl Method for Reopen {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Item> {
        let acted = issue_or_pr(context, &self.item, self.space, self.repository).await?;
        (items::act(acted.target, acted.kind, Some(acted.item), Action::Reopen))
            .send(&context.daemon)
            .await
    }
}

/// Change an issue's or PR's title, description, labels, assignees or
/// milestone, and a PR's base, reviewers or draft state, acting as
/// `shoal/items/close` does. `attachments` take paths from the client's
/// working directory, where image references in `body` to them resolve
/// too.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub item: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    #[serde(default)]
    pub add_labels: Vec<String>,
    #[serde(default)]
    pub remove_labels: Vec<String>,
    #[serde(default)]
    pub add_assignees: Vec<String>,
    #[serde(default)]
    pub remove_assignees: Vec<String>,
    #[serde(default)]
    pub milestone: Option<MilestoneChange>,
    #[serde(default)]
    pub base: Option<BranchName>,
    #[serde(default)]
    pub add_reviewers: Vec<String>,
    #[serde(default)]
    pub remove_reviewers: Vec<String>,
    #[serde(default)]
    pub draft: Option<bool>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Edit {
    const NAME: &'static str = "shoal/items/edit";
    const CLIENT: Option<&'static str> = Some("shoal_client::items::act");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("item");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Item;
}

impl Method for Edit {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Item> {
        let (body, attachments) = files::content(context.directory(), self.body, self.attachments)?;
        let changes = Changes {
            title: self.title,
            body,
            base: self.base,
            add_labels: self.add_labels,
            remove_labels: self.remove_labels,
            add_reviewers: self.add_reviewers,
            remove_reviewers: self.remove_reviewers,
            add_assignees: self.add_assignees,
            remove_assignees: self.remove_assignees,
            milestone: self.milestone,
            draft: self.draft,
            attachments,
        };
        let acted = issue_or_pr(context, &self.item, self.space, self.repository).await?;
        let action = Action::edit(changes);
        (items::act(acted.target, acted.kind, Some(acted.item), action))
            .send(&context.daemon)
            .await
    }
}

/// Add the caller's reaction to an issue's or PR's comment or description,
/// or with `remove`, take it back, acting as `shoal/items/close` does.
/// `shoal/forge/reactions` lists the names its forge takes.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct React {
    pub item: String,
    pub reaction: String,
    /// The post as `shoal view` numbers it: 1 for the item's description,
    /// then its comments and review comments in the order they were made.
    #[serde(default = "description")]
    pub post: u32,
    #[serde(default)]
    pub remove: bool,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

fn description() -> u32 {
    1
}

impl Declaration for React {
    const NAME: &'static str = "shoal/items/react";
    const CLIENT: Option<&'static str> = Some("shoal_client::items::act");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("item");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Item;
}

impl Method for React {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Item> {
        let change = ReactionChange {
            post: self.post,
            content: self.reaction,
            remove: self.remove,
        };
        let acted = issue_or_pr(context, &self.item, self.space, self.repository).await?;
        let action = Action::React(change);
        (items::act(acted.target, acted.kind, Some(acted.item), action))
            .send(&context.daemon)
            .await
    }
}
