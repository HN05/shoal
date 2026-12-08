//! Registered repositories and changes to their registration.
use super::Execution;
use crate::forge::repo::remote_url::source_name;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::{RepositoryId, RepositoryNumber};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Repository {
    pub id: RepositoryId,
    /// The number that selects it, as `shoal repo ls` shows.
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
    /// Registered by `shoal contribute`: removed once nothing of it is left.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub contribution: bool,
    /// The URL the other machines of the hub clone it from, while it is
    /// shared with them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_url: Option<String>,
}

impl Repository {
    /// The explicit name, or the last path component of the source.
    pub fn display_name(&self) -> &str {
        self.name
            .as_deref()
            .unwrap_or_else(|| source_name(&self.source))
    }
}

/// A repository `shoal contribute` registered, or found registered.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Contribution {
    pub repository: Repository,
    /// The URL of the user's fork its branches push to; none where they
    /// push to it directly, or where it was registered otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork: Option<String>,
}

/// The registered repository a worktree outside Shoal belongs to.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeRepository {
    /// The one whose checkout owns it, or the only one sharing its origin.
    Owner(RepositoryId),
    /// Those the caller picks among: the ones sharing its origin, else
    /// every one it sees.
    Candidates(Vec<Repository>),
}

/// A saved edit of a repository's local config and the backup it kept.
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
    /// Canonical worktree paths removed during this operation and prior retry attempts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workspace_paths: Vec<PathBuf>,
}

/// What removing a repository would remove on its machine: its spaces,
/// with the work of their own it would lose.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RepositoryRemovalPreview {
    pub repository: Repository,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spaces: Vec<SpaceWork>,
    /// The checkout's linked worktrees outside Shoal, which the removal
    /// refuses unless forced, and then deletes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub foreign_worktrees: Vec<PathBuf>,
    /// Why the removal would be refused, as far as the preview reads it,
    /// such as for worktrees outside Shoal without the force; none when it
    /// would go ahead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<String>,
}

/// A space a repository's removal removes.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SpaceWork {
    #[serde(flatten)]
    pub space: super::SpaceRef,
    pub number: shoal_ids::space_ids::SpaceNumber,
    /// What its worktree holds that neither a branch nor a remote keeps;
    /// none for a chat, or a worktree that could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<WorktreeWork>,
}

/// What a worktree holds that neither a branch nor a remote keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorktreeWork {
    /// It has uncommitted or untracked files.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dirty: bool,
    /// Commits no remote or default branch has.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unpushed_commits: u64,
}

fn is_zero(count: &u64) -> bool {
    *count == 0
}

/// The repository directories a move would take into `directory`, the
/// canonical directory that holds `root_dir`'s repositories.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RepositoryMoves {
    pub directory: PathBuf,
    pub repositories: Vec<Repository>,
    /// The commands and agents running in their workspaces, which must stop
    /// before the move.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub executions: Vec<Execution>,
    /// The chats without a repository whose files move with the root,
    /// running, stopped or removed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chats: Vec<crate::space_names::SpaceName>,
}

/// A repository directory moved into the configured `root_dir`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct MovedRepository {
    /// The registration as recorded after the move.
    pub repository: Repository,
    pub from: PathBuf,
    /// The workspace paths before the move.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workspace_paths: Vec<PathBuf>,
}
