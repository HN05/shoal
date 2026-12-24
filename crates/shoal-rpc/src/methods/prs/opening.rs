//! PRs a method opens by pushing a branch, each in a daemon operation the
//! call follows to its end. Where the push or the PR needs approval, the
//! call proposes it and fails with `approval_pending`. Cancelling the call
//! leaves the operation running.
use anyhow::Context as _;
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, operations as started, output::items::Revert as Reverted};
use shoal_protocol::{
    approvals::Undecided,
    forge::items::{attach::Attachment, create::PullOptions, item::Opened, link::LinkKind},
    links::{OpenOutcome, revert::RevertOutcome},
    protocol::{ErrorCode, operations::OperationRef},
    space_names::SpaceSelector,
};
use shoal_refs::BranchName;

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    files, operations,
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// Push the branch of the workspace `workspace`, else the caller's own, open
/// its PR or find its open PR, and link it. `title` defaults to the linked
/// issue's title, then the last commit's subject; `base` to the base
/// workspace's branch, then the default branch. `attachments` take paths
/// from the client's working directory, where image references in `body`
/// to them resolve too.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Open {
    #[serde(default)]
    pub workspace: Option<SpaceSelector>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    #[serde(default)]
    pub base: Option<BranchName>,
    #[serde(default)]
    pub draft: Option<bool>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub reviewers: Vec<String>,
    #[serde(default)]
    pub assignees: Vec<String>,
    #[serde(default)]
    pub milestone: Option<String>,
}

impl Declaration for Open {
    const NAME: &'static str = "shoal/prs/open";
    const CLIENT: Option<&'static str> = Some("shoal_client::operations::start_pull_opening");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Opened;
}

impl Method for Open {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Opened> {
        let workspace = current::own_space(context, self.workspace).await?;
        let (body, attachments) = files::content(context.directory(), self.body, self.attachments)?;
        let options = PullOptions {
            title: self.title,
            body,
            base: self.base,
            draft: self.draft,
            labels: self.labels,
            reviewers: self.reviewers,
            assignees: self.assignees,
            milestone: self.milestone,
            attachments,
        };
        let env = Some(context.env().clone());
        let starting = started::start_pull_opening(workspace, options, env);
        let operation = OperationRef::here(starting.send(&context.daemon).await?.id);
        opened(operations::ended(&context.daemon, operation).await?)
    }
}

/// Revert the merged PR `pr`, else the linked PR of the space `space`, in a
/// new workspace of that space's repository, and open the revert's PR. The
/// space defaults to the caller's own. `title`, `body`, `draft`, `labels`
/// and `reviewers` describe the revert's PR as `shoal/prs/open` takes them.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Revert {
    #[serde(default)]
    pub pr: Option<String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    #[serde(default)]
    pub draft: Option<bool>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub reviewers: Vec<String>,
}

impl Declaration for Revert {
    const NAME: &'static str = "shoal/prs/revert";
    const CLIENT: Option<&'static str> = Some("shoal_client::operations::start_revert");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Reverted;
}

impl Method for Revert {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Reverted> {
        let space = current::own_space(context, self.space).await?;
        let pr = match self.pr {
            Some(text) => Some(merged_pr(context, &text).await?),
            None => None,
        };
        let (body, attachments) = files::content(context.directory(), self.body, self.attachments)?;
        let options = PullOptions {
            title: self.title,
            body,
            draft: self.draft,
            labels: self.labels,
            reviewers: self.reviewers,
            attachments,
            ..PullOptions::default()
        };
        let env = Some(context.env().clone());
        let starting = started::start_revert(space.clone(), pr, options, env);
        let operation = OperationRef::in_space(starting.send(&context.daemon).await?.id, space);
        reverted(*operations::ended::<Box<RevertOutcome>>(&context.daemon, operation).await?)
    }
}

/// The PR `text` names; an issue or CI run fails with `invalid_target`.
async fn merged_pr<D: Daemon>(
    context: &Context<D>,
    text: &str,
) -> anyhow::Result<shoal_protocol::forge::items::reference::ItemInput> {
    match current::item_input(context, text).await? {
        (LinkKind::Pr, pr) => Ok(pr),
        _ => Err(current::invalid(format!(
            "{text} names no PR, which a revert takes"
        ))),
    }
}

/// The PR an opening opened, or the request that awaits approval.
fn opened(outcome: OpenOutcome) -> anyhow::Result<Opened> {
    match outcome {
        OpenOutcome::Opened(opened) => Ok(*opened),
        OpenOutcome::Proposed(proposed) => Err(Undecided(proposed.proposed).into()),
    }
}

/// The revert's PR with the workspace it was opened from, its warning
/// among the PR's.
fn reverted(reverted: RevertOutcome) -> anyhow::Result<Reverted> {
    let outcome = (reverted.outcome).context("the revert ended without its PR")?;
    let mut opened = opened(outcome)?;
    opened.warnings.extend(reverted.warning);
    Ok(Reverted {
        opened,
        workspace: reverted.workspace.map(|workspace| *workspace),
    })
}

#[cfg(test)]
mod tests;
