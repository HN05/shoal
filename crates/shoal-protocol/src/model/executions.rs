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
    pub space_id: SpaceId,
    pub state: ExecutionState,
    pub wrapper: Option<Identity>,
    pub child: Option<Identity>,
    pub group_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<crate::sessions::Origin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::agent::Agent>,
    #[serde(default, flatten)]
    pub model: crate::agent::ModelChoice,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<crate::config::modes::ModeName>,
    #[serde(
        default,
        skip_serializing_if = "crate::config::permissions::PermissionsConfig::is_empty"
    )]
    pub narrowing: crate::config::permissions::PermissionsConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<Protection>,
}

/// What only a workspace has, such as setup, ports and merges, is absent for
/// a chat.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ExecutionPlan {
    pub id: ExecutionId,
    pub space: ExecutionSpace,
    pub scope_token: crate::scope_tokens::ScopeToken,
    pub setup_cmd: Option<PathBuf>,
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
    pub tier: crate::executions::Tier,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExecutionSpace {
    pub id: SpaceId,
    pub number: SpaceNumber,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<super::RefWorktree>,
    pub path: PathBuf,
}

impl ExecutionSpace {
    pub fn directory_name(&self) -> &str {
        super::workspaces::directory_name(&self.path)
    }
}

impl<W: super::RepositoryPart> From<&super::Space<W>> for ExecutionSpace {
    fn from(space: &super::Space<W>) -> Self {
        Self {
            id: space.id.clone(),
            number: space.number,
            worktree: space.space_ref().worktree,
            path: space.workdir.path().to_owned(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CopyIgnored {
    /// Gitignore-style patterns of the entries it leaves out.
    pub exclude: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SpacePlaces {
    pub executions: Vec<Execution>,
    pub places: Vec<crate::sessions::Origin>,
    pub agent_moves: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OwnedPlace {
    pub space_id: SpaceId,
    pub origin: crate::sessions::Origin,
}
