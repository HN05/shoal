//! Issue changes a PR has no counterpart of. A proposed issue fails with
//! `approval_pending` and the request.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, items};
use shoal_protocol::{
    approvals::Undecided,
    forge::items::{
        attach::Attachment,
        create::NewIssue,
        dependency::{BlockerChanges, IssueBlockers},
        item::Opened,
        reference::ItemInput,
        sub_issue::{SubIssueChanges, SubIssueList},
    },
    links::OpenOutcome,
    protocol::ErrorCode,
    space_names::SpaceSelector,
};

use super::items::{issue_or_pr, issue_or_pr_input};
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    files,
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// Open an issue from the space `space`, else from the one the client's
/// working directory is in, in its repository, or in the one `repository`
/// names: a registered one by its selector, such as `r3`, or any by
/// OWNER/NAME or a URL. `link` assigns it to that space, and
/// `blockers` name the issues it waits for. `attachments` take paths from
/// the client's working directory, where image references in `body` to
/// them resolve too.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Open {
    pub title: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub assignees: Vec<String>,
    #[serde(default)]
    pub milestone: Option<String>,
    #[serde(default)]
    pub link: bool,
    /// Each issue's URL or selector, such as `i42` for one of the
    /// repository the request acts in.
    #[serde(default)]
    pub blockers: Vec<String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Open {
    const NAME: &'static str = "shoal/issues/open";
    const CLIENT: Option<&'static str> = Some("shoal_client::items::open_issue");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("title");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Opened;
}

impl Method for Open {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Opened> {
        let target = current::repo_target(context, self.space, self.repository, None).await?;
        let blockers = issues(context, self.blockers).await?;
        let (body, attachments) = files::content(context.directory(), self.body, self.attachments)?;
        let issue = NewIssue {
            title: self.title,
            body: body.unwrap_or_default(),
            labels: self.labels,
            assignees: self.assignees,
            milestone: self.milestone,
            attachments,
        };
        let opening = items::open_issue(target, issue, self.link, blockers);
        match opening.send(&context.daemon).await? {
            OpenOutcome::Opened(opened) => Ok(*opened),
            OpenOutcome::Proposed(proposed) => Err(Undecided(proposed.proposed).into()),
        }
    }
}

/// Add and remove the issues an issue waits for, acting as `shoal/items/close`
/// does.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditBlockers {
    pub item: String,
    /// Each issue's URL or selector, such as `i42` for one of the
    /// repository the request acts in.
    #[serde(default)]
    pub add: Vec<String>,
    #[serde(default)]
    pub remove: Vec<String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for EditBlockers {
    const NAME: &'static str = "shoal/issues/edit_blockers";
    const CLIENT: Option<&'static str> = Some("shoal_client::items::edit_issue_blockers");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("item");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = IssueBlockers;
}

impl Method for EditBlockers {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<IssueBlockers> {
        let acted = issue_or_pr(context, &self.item, self.space, self.repository).await?;
        let changes = BlockerChanges {
            add: issues(context, self.add).await?,
            remove: issues(context, self.remove).await?,
        };
        (items::edit_issue_blockers(acted.target, Some(acted.item), changes))
            .send(&context.daemon)
            .await
    }
}

/// Add and remove an issue's sub-issues, acting as `shoal/items/close`
/// does.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditSubIssues {
    pub item: String,
    /// Each issue's URL or selector, such as `i42` for one of the
    /// repository the request acts in.
    #[serde(default)]
    pub add: Vec<String>,
    #[serde(default)]
    pub remove: Vec<String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for EditSubIssues {
    const NAME: &'static str = "shoal/issues/edit_sub_issues";
    const CLIENT: Option<&'static str> = Some("shoal_client::items::edit_sub_issues");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("item");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = SubIssueList;
}

impl Method for EditSubIssues {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<SubIssueList> {
        let acted = issue_or_pr(context, &self.item, self.space, self.repository).await?;
        let changes = SubIssueChanges {
            add: issues(context, self.add).await?,
            remove: issues(context, self.remove).await?,
        };
        (items::edit_sub_issues(acted.target, Some(acted.item), changes))
            .send(&context.daemon)
            .await
    }
}

/// The issues or PRs `texts` name, as [`issue_or_pr_input`] takes each.
async fn issues<D: Daemon>(
    context: &Context<D>,
    texts: Vec<String>,
) -> anyhow::Result<Vec<ItemInput>> {
    let mut items = Vec::with_capacity(texts.len());
    for text in texts {
        items.push(issue_or_pr_input(context, &text).await?.1);
    }
    Ok(items)
}
