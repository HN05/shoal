use super::Execution;
use crate::forge::repo::remote_url::source_name;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::{RepositoryId, RepositoryNumber};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Repository {
    pub id: RepositoryId,
    pub number: RepositoryNumber,
    pub path: PathBuf,
    pub source: String,
    /// Monotonic usage counter; higher means more recently used.
    pub last_used: i64,
    pub name: Option<String>,
    /// `<root_dir>/<name>`: parent of this repository's workspaces and of its
    /// URL clone. Reserved at registration and moved only into a new
    /// `root_dir`.
    pub workspaces_dir: PathBuf,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub contribution: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_url: Option<String>,
    /// The URL its origin remote is fetched from, as its machine last read
    /// it; none for a checkout without one, and until a read finds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

impl Repository {
    /// What matches it with other machines' registrations of the same
    /// origin; none matches no other.
    pub fn origin_key(&self) -> Option<crate::repository::OriginKey> {
        self.origin.as_deref().map(crate::repository::OriginKey::of)
    }

    pub fn display_name(&self) -> &str {
        self.name
            .as_deref()
            .unwrap_or_else(|| source_name(&self.source))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Contribution {
    pub repository: Repository,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeRepository {
    Owner(RepositoryId),
    Candidates(Vec<Repository>),
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct LocalConfigEdit {
    pub config: PathBuf,
    pub backup: Option<PathBuf>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RepositoryRemoval {
    pub removed: bool,
    pub repository_id: RepositoryId,
    pub path: PathBuf,
    pub workspaces_removed: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workspace_paths: Vec<PathBuf>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RepositoryRemovalPreview {
    pub repository: Repository,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spaces: Vec<SpaceWork>,
    /// The checkout's linked worktrees outside Shoal, which the removal
    /// refuses unless forced, and then deletes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub foreign_worktrees: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SpaceWork {
    #[serde(flatten)]
    pub space: super::SpaceRef,
    pub number: shoal_ids::space_ids::SpaceNumber,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<WorktreeWork>,
    /// The worktrees the space holds without working in them, which the
    /// removal deletes with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<HeldWorktreeWork>,
}

/// A worktree a space holds, with what of its own its removal would lose:
/// none when it cannot be read now.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct HeldWorktreeWork {
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<WorktreeWork>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorktreeWork {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dirty: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unpushed_commits: u64,
}

fn is_zero(count: &u64) -> bool {
    *count == 0
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RepositoryMoves {
    pub directory: PathBuf,
    pub repositories: Vec<Repository>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub executions: Vec<Execution>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    /// Those without a repository, whose files move too.
    pub spaces: Vec<crate::space_names::SpaceName>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct MovedRepository {
    pub repository: Repository,
    pub from: PathBuf,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workspace_paths: Vec<PathBuf>,
}
