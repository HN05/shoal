//! How a workspace's committed and unsaved work differs from what it
//! builds on.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, diffs};
use shoal_protocol::{
    model::{ConflictCheck, DiffBase},
    protocol::ErrorCode,
    space_names::SpaceSelector,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// The commit a workspace's diff starts from, with the worktree and the
/// machine that has it; the workspace `workspace`, else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Base {
    #[serde(default)]
    pub workspace: Option<SpaceSelector>,
}

impl Declaration for Base {
    const NAME: &'static str = "shoal/diffs/base";
    const CLIENT: Option<&'static str> = Some("shoal_client::diffs::diff_base");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = DiffBase;
}

impl Method for Base {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<DiffBase> {
        let workspace = current::own_space(context, self.workspace).await?;
        diffs::diff_base(workspace).send(&context.daemon).await
    }
}

/// The files where a workspace's committed HEAD conflicts with the branch
/// `target`, else with its base workspace's branch or the default branch,
/// and the sensitive paths both sides change; the workspace `workspace`,
/// else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Conflicts {
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub workspace: Option<SpaceSelector>,
}

impl Declaration for Conflicts {
    const NAME: &'static str = "shoal/diffs/conflicts";
    const CLIENT: Option<&'static str> = Some("shoal_client::diffs::conflicts");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = ConflictCheck;
}

impl Method for Conflicts {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<ConflictCheck> {
        let workspace = current::own_space(context, self.workspace).await?;
        let checking = diffs::conflicts(workspace, self.target);
        checking.send(&context.daemon).await
    }
}
