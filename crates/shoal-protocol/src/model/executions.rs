//! Executions and the plans and places they run with.
use super::{MergePlan, PortReservation, Protection, UnmergePlan};
use crate::processes::Identity;
use crate::state::ExecutionState;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use std::path::PathBuf;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Execution {
    pub id: ExecutionId,
    /// The space it runs in, a workspace or a chat.
    pub space_id: SpaceId,
    pub state: ExecutionState,
    pub wrapper: Option<Identity>,
    pub child: Option<Identity>,
    pub group_id: Option<u32>,
    /// Where it runs in a terminal host, when its wrapper runs in one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<crate::sessions::Origin>,
    /// The agent it runs, when it runs one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::agent::Agent>,
    /// The model and effort its agent runs with.
    #[serde(default, flatten)]
    pub model: crate::agent::ModelChoice,
    /// The mode its agent started in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<crate::config::modes::ModeName>,
    /// The permissions `--permission` gave its agent, which apply as
    /// given whatever its mode's.
    #[serde(
        default,
        skip_serializing_if = "crate::config::permissions::PermissionsConfig::is_empty"
    )]
    pub narrowing: crate::config::permissions::PermissionsConfig,
    /// Why Shoal stopped its agent, while its wrapper waits to restore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<Protection>,
}

/// Everything the execution wrapper needs to launch a tracked command.
/// What only a workspace has, such as setup, ports and merges, is absent
/// for a chat.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ExecutionPlan {
    pub id: ExecutionId,
    pub space: ExecutionSpace,
    pub scope_token: crate::scope_tokens::ScopeToken,
    /// Absolute setup command path when the execution runs configured setup.
    pub setup_cmd: Option<PathBuf>,
    /// Copy the main checkout's ignored files before the setup command.
    pub copy_ignored: Option<CopyIgnored>,
    pub ports: Vec<PortReservation>,
    /// Serde reads an `OsString` only on Unix and Windows. A wasm32 client
    /// never reads an execution's plan, so it skips the field.
    #[serde(default)]
    #[cfg_attr(not(unix), serde(skip), schemars(skip))]
    pub environment: std::collections::BTreeMap<String, std::ffi::OsString>,
    pub merge: Option<Box<MergePlan>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unmerge: Option<Box<UnmergePlan>>,
    /// The wrapper tells the daemon before a hangup or terminate signal
    /// stops the command, so the daemon first ends what the command runs
    /// elsewhere, such as a CI job's run on its forge.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reports_signals: bool,
    /// The tier the command runs in.
    pub tier: crate::executions::Tier,
}

/// The space an execution runs in, a workspace or a chat, as its wrapper
/// reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExecutionSpace {
    pub id: SpaceId,
    pub number: SpaceNumber,
    /// The worktree it owns, which gives its processes a worktree's
    /// identity; none for a chat.
    #[serde(flatten, with = "super::ref_worktree")]
    #[schemars(with = "super::ref_worktree::Tagged<super::RefWorktree>")]
    pub worktree: Option<super::RefWorktree>,
    /// The directory its commands run in.
    pub path: PathBuf,
}

impl ExecutionSpace {
    /// The name of the directory its commands run in.
    pub fn directory_name(&self) -> &str {
        super::workspaces::directory_name(&self.path)
    }

    /// The kind people read: whether it has a worktree.
    pub fn kind(&self) -> super::SpaceKind {
        super::SpaceKind::of(self.worktree.is_some())
    }
}

impl<W: super::WorktreePart> From<&super::Space<W>> for ExecutionSpace {
    fn from(space: &super::Space<W>) -> Self {
        Self {
            id: space.id.clone(),
            number: space.number,
            worktree: space.space_ref().worktree,
            path: space.workdir.path().to_owned(),
        }
    }
}

/// Setup's copy of the main checkout's ignored files.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CopyIgnored {
    /// Gitignore-style patterns of the entries it leaves out.
    pub exclude: Vec<String>,
}

/// Where a space's executions were recorded running, with their agents, and
/// the places Shoal created for it, a workspace's or a chat's.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SpacePlaces {
    pub executions: Vec<Execution>,
    pub places: Vec<crate::sessions::Origin>,
    /// Whether a conversion moves its agent to its new place, where an
    /// attach follows it from a session the move ends.
    pub agent_moves: bool,
}

/// A place Shoal created for a space, a workspace or a chat, which closes
/// with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OwnedPlace {
    pub space_id: SpaceId,
    pub origin: crate::sessions::Origin,
}
