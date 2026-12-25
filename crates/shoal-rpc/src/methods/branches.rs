//! Branches: a workspace's own, which `workspace` names and which defaults
//! to the caller's own space, and those of a repository's forge, which
//! `space` and `repository` find as [`current::repo_target`] does.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{branches, connection::Daemon, output::workspaces::Bases, workspaces};
use shoal_protocol::{
    branches::{BranchDeletion, BranchPlanDigest, DeletedBranch, ListedBranch},
    model::{BranchTarget, Workspace},
    protocol::{ErrorCode, NewBranch},
    space_names::SpaceSelector,
};
use shoal_refs::BranchName;

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// The forge's branches, only the merged or only the unmerged ones when
/// `merged` says, each with its open PRs and the space that works on it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub merged: Option<bool>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/branches/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::branches::list");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<ListedBranch>;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<ListedBranch>> {
        let target = current::repo_target(context, self.space, self.repository, None).await?;
        branches::list(target, self.merged)
            .send(&context.daemon)
            .await
    }
}

/// The merged branches `shoal/branches/delete_merged` would delete from
/// the forge, each at the commit it is at.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanMergedDeletion {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for PlanMergedDeletion {
    const NAME: &'static str = "shoal/branches/plan_merged_deletion";
    const CLIENT: Option<&'static str> = Some("shoal_client::branches::plan_merged_deletion");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<BranchTarget>;
}

impl Method for PlanMergedDeletion {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<BranchTarget>> {
        let target = current::repo_target(context, self.space, self.repository, None).await?;
        branches::plan_merged_deletion(&context.daemon, target).await
    }
}

/// Delete the merged branches `plan`, from
/// `shoal/branches/plan_merged_deletion`, names from the forge, only while
/// the forge's merged branches are still those, at the same commits.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteMerged {
    pub plan: Vec<BranchTarget>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for DeleteMerged {
    const NAME: &'static str = "shoal/branches/delete_merged";
    const CLIENT: Option<&'static str> = Some("shoal_client::branches::delete");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<DeletedBranch>;
}

impl Method for DeleteMerged {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<DeletedBranch>> {
        let target = current::repo_target(context, self.space, self.repository, None).await?;
        let deletion = BranchDeletion::Merged(BranchPlanDigest::of(&self.plan)?);
        branches::delete(&context.daemon, target, deletion).await
    }
}

/// Delete `branches` from the forge; one that isn't merged only when
/// `force`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Delete {
    pub branches: Vec<BranchName>,
    #[serde(default)]
    pub force: bool,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Delete {
    const NAME: &'static str = "shoal/branches/delete";
    const CLIENT: Option<&'static str> = Some("shoal_client::branches::delete");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("branches");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<DeletedBranch>;
}

impl Method for Delete {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<DeletedBranch>> {
        let target = current::repo_target(context, self.space, self.repository, None).await?;
        let deletion = BranchDeletion::Named {
            branches: self.branches,
            force: self.force,
        };
        branches::delete(&context.daemon, target, deletion).await
    }
}

/// Put a workspace on the new branch `name` at its current commit or,
/// with `pull_head` in place of a name, on `pr-<number>`, which pushes to
/// the head branch of the fork PR it is at.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Create {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub pull_head: bool,
    #[serde(default)]
    pub workspace: Option<SpaceSelector>,
}

impl Declaration for Create {
    const NAME: &'static str = "shoal/branches/create";
    const CLIENT: Option<&'static str> = Some("shoal_client::workspaces::create_branch");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Workspace;
}

impl Method for Create {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Workspace> {
        let branch = match (self.name, self.pull_head) {
            (Some(name), false) => NewBranch::Named(name),
            (None, true) => NewBranch::PullHead,
            _ => {
                let message = "name the new branch or pass pull_head, not both";
                return Err(current::invalid(message.to_owned()));
            }
        };
        let workspace = current::own_space(context, self.workspace).await?;
        (workspaces::create_branch(workspace, branch))
            .send(&context.daemon)
            .await
    }
}

/// Rename a workspace's branch to `name`, on the forge too once pushed.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rename {
    pub name: String,
    #[serde(default)]
    pub workspace: Option<SpaceSelector>,
}

impl Declaration for Rename {
    const NAME: &'static str = "shoal/branches/rename";
    const CLIENT: Option<&'static str> = Some("shoal_client::workspaces::rename_branch");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Workspace;
}

impl Method for Rename {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Workspace> {
        let workspace = current::own_space(context, self.workspace).await?;
        (workspaces::rename_branch(workspace, self.name))
            .send(&context.daemon)
            .await
    }
}

/// The worktree a workspace's branch builds on, and those that build on
/// it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Base {
    #[serde(default)]
    pub workspace: Option<SpaceSelector>,
}

impl Declaration for Base {
    const NAME: &'static str = "shoal/branches/base";
    const CLIENT: Option<&'static str> = Some("shoal_client::workspaces::inspect");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Bases;
}

impl Method for Base {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Bases> {
        let workspace = current::own_space(context, self.workspace).await?;
        let inspection = workspaces::inspect(workspace).send(&context.daemon).await?;
        Ok(bases(&inspection.workspace))
    }
}

/// Build a workspace's branch on the workspace `base` names, such as
/// `s12` or its name.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetBase {
    pub base: String,
    #[serde(default)]
    pub workspace: Option<SpaceSelector>,
}

impl Declaration for SetBase {
    const NAME: &'static str = "shoal/branches/set_base";
    const CLIENT: Option<&'static str> = Some("shoal_client::workspaces::set_base");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("base");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Bases;
}

impl Method for SetBase {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Bases> {
        let base = base_named(context, self.base).await?;
        let workspace = current::own_space(context, self.workspace).await?;
        let set = workspaces::set_base(workspace, Some(base));
        Ok(bases(&set.send(&context.daemon).await?))
    }
}

/// Build a workspace's branch on the default branch again.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClearBase {
    #[serde(default)]
    pub workspace: Option<SpaceSelector>,
}

impl Declaration for ClearBase {
    const NAME: &'static str = "shoal/branches/clear_base";
    const CLIENT: Option<&'static str> = Some("shoal_client::workspaces::set_base");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Bases;
}

impl Method for ClearBase {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Bases> {
        let workspace = current::own_space(context, self.workspace).await?;
        let cleared = workspaces::set_base(workspace, None);
        Ok(bases(&cleared.send(&context.daemon).await?))
    }
}

/// `base`, with `s.` and the other selectors of the current space as the
/// space's ID.
async fn base_named<D: Daemon>(context: &Context<D>, base: String) -> anyhow::Result<String> {
    match SpaceSelector::POSITION.parse_current(&base) {
        Some(named) => {
            let selector = SpaceSelector::Current(
                named.map_err(|refusal| current::invalid(refusal.to_string()))?,
            );
            Ok(current::space(context, selector).await?.to_string())
        }
        None => Ok(base),
    }
}

fn bases(workspace: &Workspace) -> Bases {
    Bases {
        base_worktree: workspace.base_worktree.clone(),
        stacked_worktrees: workspace.stacked_worktrees.clone(),
    }
}
