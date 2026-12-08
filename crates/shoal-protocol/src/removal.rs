//! What removing a space would discard, what the caller confirmed, and what
//! the removal did.
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_refs::{BranchName, CommitId};

use crate::model::{Space, SpaceRef, Workspace};
use crate::state::WorkspaceState;

#[cfg(test)]
mod tests;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RemovalCheck {
    pub workspace: Workspace,
    pub running_commands: usize,
    /// Processes using the directory, when requested by the inspection policy.
    pub processes: Vec<String>,
    /// Uncommitted or untracked files of its own.
    pub dirty: bool,
    /// Uncommitted or untracked files that are those a copy started with,
    /// which its starting checkpoint keeps, so removal deletes them as it
    /// deletes nothing of the workspace's own.
    #[serde(default)]
    pub starting_files: bool,
    /// Git porcelain status lines, with quoted paths and individual untracked files.
    #[serde(default)]
    pub changed_files: Vec<String>,
    #[serde(default)]
    pub changed_files_omitted: usize,
    /// A checkpoint would keep the unsaved files, when requested with them.
    #[serde(default)]
    pub unsaved_files_archived: bool,
    /// Git no longer knows the worktree: removal deletes what is left of
    /// it, whose unsaved files are those that differ from its branch's
    /// commit.
    #[serde(default)]
    pub disowned: bool,
    /// Commits reachable from neither a remote-tracking branch nor the local
    /// default branch, so removing the worktree could lose them; zero when the
    /// default branch already has HEAD's changes.
    pub unpushed_commits: u64,
    pub branch: Option<BranchName>,
    /// HEAD's commit.
    #[serde(default)]
    pub head: Option<CommitId>,
    /// The local default branch or its remote-tracking branch records HEAD's
    /// tree or has its changes, merged, squashed or rebased.
    pub matches_default_branch: bool,
    /// The local branch the workspace builds on, other than the default
    /// branch, has HEAD's changes that neither a remote nor the default
    /// branch has: they are kept there under these or other commits.
    #[serde(default)]
    pub integrated: bool,
    /// Every commit no remote or default branch keeps is one a copy
    /// started with, which its starting checkpoint keeps: cleanup may remove
    /// the worktree, while removal keeps the branch.
    #[serde(default)]
    pub starting_commits: bool,
}

/// What removing a space at a request would do.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SpaceRemovalCheck {
    pub space: Space,
    /// What removing its worktree would discard; none for a space without
    /// one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<RemovalCheck>,
    /// The spaces below it, which removal takes first, each after those
    /// below it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<SpaceRef>,
    /// The IDs of the `children` that are disposable, which removal takes
    /// without asking.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disposable_children: Vec<SpaceId>,
}

/// What a removal finds of a space: a machine's record, or a start that
/// waits in the hub's pool, which goes with nothing to lose.
#[derive(Debug)]
pub enum RemovalChecked {
    Space(Box<SpaceRemovalCheck>),
    Pooled(Box<crate::hub::pool::PoolAnswer>),
}

impl TryFrom<crate::protocol::Body> for RemovalChecked {
    type Error = anyhow::Error;

    fn try_from(body: crate::protocol::Body) -> Result<Self> {
        match body {
            crate::protocol::Body::RemovalCheck(check) => Ok(Self::Space(check)),
            crate::protocol::Body::PooledSpace(pooled) => Ok(Self::Pooled(pooled)),
            body => Err(body.unexpected("RemovalCheck")),
        }
    }
}

impl SpaceRemovalCheck {
    /// Refuse to end a workspace while another lifecycle operation holds
    /// it; a preparing workspace without commands is one whose setup never
    /// started, which removal takes.
    pub fn ensure_settled(&self) -> Result<()> {
        if let Some(worktree) = &self.worktree {
            let state = worktree.workspace.state;
            anyhow::ensure!(
                match state {
                    WorkspaceState::Ready | WorkspaceState::Failed => true,
                    WorkspaceState::Preparing => worktree.running_commands == 0,
                    _ => false,
                },
                "workspace is {state}; wait for that operation to finish"
            );
        }
        Ok(())
    }
}

/// What a manual removal may delete that neither a branch nor a remote
/// keeps. The removal's checkpoint keeps it until it expires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UnsavedWork {
    /// What the caller saw and confirmed: uncommitted and untracked files,
    /// and the commits of a detached HEAD while HEAD is still that commit.
    /// `files_restorable` records that the caller was told the checkpoint
    /// keeps the files, so removal refuses when it cannot after all.
    /// `children` are the IDs of the spaces below it the caller saw, the
    /// only ones it may take; without them it takes whatever is below.
    Confirmed {
        files: bool,
        detached_head: Option<CommitId>,
        #[serde(default)]
        files_restorable: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        children: Option<Vec<SpaceId>>,
    },
    /// Everything, for removals that delete more than the workspace.
    All,
}

/// Consent to delete nothing.
pub static NOTHING: UnsavedWork = UnsavedWork::Confirmed {
    files: false,
    detached_head: None,
    files_restorable: false,
    children: None,
};

impl Default for UnsavedWork {
    fn default() -> Self {
        NOTHING.clone()
    }
}

impl UnsavedWork {
    /// Consent to delete nothing but the spaces `children` below it.
    pub fn taking(children: Vec<SpaceId>) -> Self {
        Self::Confirmed {
            files: false,
            detached_head: None,
            files_restorable: false,
            children: Some(children),
        }
    }

    /// Consent to delete the unsaved work `check` shows, with the spaces
    /// below it.
    pub fn confirming(check: &SpaceRemovalCheck) -> Self {
        let children = (check.children.iter()).map(|child| child.id.clone());
        Self::confirming_taking(check, children.collect())
    }

    /// Consent to delete the unsaved work `check` shows, with only the
    /// spaces `children` below it.
    pub fn confirming_taking(check: &SpaceRemovalCheck, children: Vec<SpaceId>) -> Self {
        let Some(worktree) = &check.worktree else {
            return Self::taking(children);
        };
        Self::Confirmed {
            files: worktree.dirty,
            detached_head: (worktree.head.clone()).filter(|_| worktree.detached_commits() > 0),
            files_restorable: worktree.dirty && worktree.unsaved_files_archived,
            children: Some(children),
        }
    }

    /// The IDs of the spaces below it the caller saw and lets removal
    /// take, or `None` when it may take any.
    pub fn children(&self) -> Option<&[SpaceId]> {
        match self {
            Self::Confirmed { children, .. } => children.as_deref(),
            Self::All => None,
        }
    }

    /// Whether it consents to deleting any unsaved work, which removal then
    /// forces; the children it names are no unsaved work.
    pub fn deletes_unsaved(&self) -> bool {
        match self {
            Self::All => true,
            Self::Confirmed {
                files,
                detached_head,
                ..
            } => *files || detached_head.is_some(),
        }
    }

    /// The caller was told the removal's checkpoint keeps the files.
    pub fn promises_restorable_files(&self) -> bool {
        matches!(
            self,
            Self::Confirmed {
                files_restorable: true,
                ..
            }
        )
    }

    /// The unsaved work in `check` this consent does not cover, as
    /// [`RemovalCheck::unsaved_work`] describes it.
    pub fn uncovered(&self, check: &RemovalCheck) -> Vec<String> {
        match self {
            Self::All => Vec::new(),
            Self::Confirmed {
                files,
                detached_head,
                ..
            } => {
                let commits = if detached_head.is_some() && *detached_head == check.head {
                    0
                } else {
                    check.detached_commits()
                };
                describe_unsaved(check.dirty && !files, commits)
            }
        }
    }
}

shoal_states::open_enum! {
    /// What removing a worktree did with its branch. Other values decode as
    /// `Unknown` without claiming confirmed deletion.
    BranchOutcome {
        Deleted => "deleted",
        /// The removal kept the branch.
        NotAttempted => "not_attempted",
        /// Another worktree has the branch checked out.
        RetainedCheckedOut => "retained_checked_out",
        /// Git could not delete the branch for another reason.
        RetainedFailed => "retained_failed",
        /// Git no longer listed the worktree, so the branch was not looked at.
        Retained => "retained",
    }
}

impl BranchOutcome {
    pub fn is_deleted(&self) -> bool {
        matches!(self, Self::Deleted)
    }
}

/// What removing a space did; a space without a worktree has no branch, which
/// the removal did not attempt to delete.
#[derive(Debug, Clone, Deserialize)]
pub struct RemovalResult {
    pub removed: bool,
    pub branch: Option<BranchName>,
    pub branch_outcome: BranchOutcome,
    /// Removal succeeded, but its best-effort post hook failed.
    pub hook_error: Option<String>,
    /// The spaces below it the removal took first, each after those below
    /// it.
    #[serde(default)]
    pub children: Vec<crate::space_names::SpaceName>,
}

/// How a [`RemovalResult`] writes: the existing response shape, without
/// storing a second source of truth for deletion. Deserialization likewise
/// uses only the outcome.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "RemovalResult")]
struct RemovalResponse<'a> {
    removed: bool,
    branch: &'a Option<BranchName>,
    branch_deleted: bool,
    branch_outcome: &'a BranchOutcome,
    hook_error: &'a Option<String>,
    children: &'a [crate::space_names::SpaceName],
}

impl Serialize for RemovalResult {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        RemovalResponse {
            removed: self.removed,
            branch: &self.branch,
            branch_deleted: self.branch_outcome.is_deleted(),
            branch_outcome: &self.branch_outcome,
            hook_error: &self.hook_error,
            children: &self.children,
        }
        .serialize(serializer)
    }
}

impl JsonSchema for RemovalResult {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        RemovalResponse::schema_name()
    }

    fn schema_id() -> std::borrow::Cow<'static, str> {
        RemovalResponse::schema_id()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        RemovalResponse::json_schema(generator)
    }
}

impl RemovalCheck {
    /// What removing the worktree would delete that no branch or remote
    /// keeps, one entry per kind; empty when removal loses nothing.
    pub fn unsaved_work(&self) -> Vec<String> {
        describe_unsaved(self.dirty, self.detached_commits())
    }

    /// Commits on a detached HEAD that no branch or remote has.
    fn detached_commits(&self) -> u64 {
        if self.branch.is_none() {
            self.unpushed_commits
        } else {
            0
        }
    }

    /// The branch can go with the worktree: a remote or the default branch
    /// has every one of its commits.
    pub fn branch_preserved(&self) -> bool {
        self.branch.is_some() && self.unpushed_commits == 0
    }

    /// No command or process uses the worktree.
    pub fn unused(&self) -> bool {
        self.running_commands == 0 && self.processes.is_empty()
    }

    /// Every commit is pushed or merged, or the branch the workspace builds
    /// on has their changes, or a copy started with them.
    pub fn commits_kept(&self) -> bool {
        self.unpushed_commits == 0 || self.integrated || self.starting_commits
    }

    /// Nothing would be lost: idle, clean, and every commit kept.
    pub fn safe(&self) -> bool {
        self.unused() && !self.dirty && self.commits_kept()
    }
}

fn describe_unsaved(files: bool, detached_commits: u64) -> Vec<String> {
    let mut work = Vec::new();
    if files {
        work.push("uncommitted changes or untracked files".into());
    }
    if detached_commits > 0 {
        work.push(format!(
            "{detached_commits} commit(s) on a detached HEAD that no branch or remote has"
        ));
    }
    work
}
