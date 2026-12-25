//! A workspace's checkpoints: the commits that keep its worktree, unsaved
//! files included, to return to later.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, recovery};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_protocol::{
    model::{Checkpoint, RestoredCheckpoint},
    protocol::{ErrorCode, RemoteError},
    space_names::SpaceSelector,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// Keep the worktree of the workspace `workspace`, else the caller's own,
/// with its unsaved files, as a new checkpoint named `name`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Take {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub workspace: Option<SpaceSelector>,
}

impl Declaration for Take {
    const NAME: &'static str = "shoal/checkpoints/take";
    const CLIENT: Option<&'static str> = Some("shoal_client::recovery::checkpoint");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Checkpoint;
}

impl Method for Take {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Checkpoint> {
        let workspace = current::own_space(context, self.workspace).await?;
        let taking = recovery::checkpoint(workspace, self.name);
        taking.send(&context.daemon).await
    }
}

/// The checkpoints of the workspace `workspace`, else the caller's own,
/// oldest first.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub workspace: Option<SpaceSelector>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/checkpoints/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::recovery::checkpoints");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<Checkpoint>;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Checkpoint>> {
        let workspace = current::own_space(context, self.workspace).await?;
        match recovery::checkpoints(&context.daemon, &workspace).await? {
            Some(checkpoints) => Ok(checkpoints),
            None => Err(RemoteError {
                code: ErrorCode::NotFound,
                message: format!("no workspace {workspace}"),
            }
            .into()),
        }
    }
}

/// Return the workspace `workspace`, else the caller's own, to its
/// checkpoint `checkpoint`, keeping the state before it in a new one.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Restore {
    pub checkpoint: CheckpointNumber,
    #[serde(default)]
    pub workspace: Option<SpaceSelector>,
}

impl Declaration for Restore {
    const NAME: &'static str = "shoal/checkpoints/restore";
    const CLIENT: Option<&'static str> = Some("shoal_client::recovery::restore_checkpoint");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("checkpoint");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = RestoredCheckpoint;
}

impl Method for Restore {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<RestoredCheckpoint> {
        let workspace = current::own_space(context, self.workspace).await?;
        let restoring = recovery::restore_checkpoint(workspace, self.checkpoint);
        restoring.send(&context.daemon).await
    }
}
