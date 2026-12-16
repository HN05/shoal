//! The record of each workspace's row: what Shoal keeps of a workspace
//! beside the columns SQL keys, checks or indexes. `shoal-spaces` writes
//! it, and the store's shared reads read it too.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;
use shoal_refs::BranchName;

use std::path::PathBuf;

use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::worktree_ids::{WorktreeId, WorktreeNumber};
use shoal_protocol::forge::numbers::PullNumber;
use shoal_protocol::model::{Base, Checkout, Head, MadeFor, StartingCommit};
use shoal_protocol::state::WorkspaceState;
use shoal_refs::CommitId;

use crate::kinds::{Index, Lifecycle, OnRemove, Reference};
use crate::repositories::RepositoryKind;
use crate::rows::StoredMadeFor;
use crate::{Key, State};
use shoal_protocol::subscriptions::changes::Affected;

crate::stored_record! {
    /// What a workspace's row keeps beside its columns.
    pub WorkspaceRecord(StoredWorkspace) in workspaces.record;
    samples = tests::workspaces();
}

crate::stored_record! {
    /// A worktree, a record of its own that spaces reach through their
    /// access to it: where its lifecycle stands and what it builds on. Core
    /// keeps the worktrees, which other subsystems' records name, and
    /// `shoal-spaces` alone writes them.
    pub WorkspaceKind(WorkspaceRow) kind workspaces {
        const REFERENCES: &'static [Reference<WorkspaceRow>] = &[REPOSITORY];
        const UNIQUE: &'static [Index<WorkspaceRow>] = &[BY_PATH, BY_WORKTREE_NUMBER];
        const INDEXES: &'static [Index<WorkspaceRow>] = &[BY_BASE];
        const LIFECYCLE: Option<Lifecycle<WorkspaceRow>> = Some(Lifecycle {
            field: "state",
            state: |workspace| workspace.state.as_str(),
            moves: MOVES,
        });

        fn key(workspace: &WorkspaceRow) -> Key {
            Key::new(workspace.id.as_str())
        }

        fn affects(_state: &State, workspace: &WorkspaceRow) -> Vec<Affected> {
            let base = workspace.base_worktree_id.clone().map(Affected::Worktree);
            [Affected::Worktree(workspace.id.clone())].into_iter().chain(base).collect()
        }
    }
    schema = crate::CORE;
    writer = pub WorkspaceWriter;
    samples = tests::workspace_rows();
}

/// A worktree goes with its repository.
const REPOSITORY: Reference<WorkspaceRow> = Reference::kind::<RepositoryKind>(
    "repository",
    |workspace| Some(Key::new(workspace.repository_id.as_str())),
    OnRemove::Cascade,
);

/// The workspace of each worktree directory.
pub const BY_PATH: Index<WorkspaceRow> = Index {
    name: "by_path",
    key: |workspace| Some(Key::new(workspace.path.to_string_lossy())),
};

/// The workspace each worktree number names.
pub const BY_WORKTREE_NUMBER: Index<WorkspaceRow> = Index {
    name: "by_worktree_number",
    key: |workspace| Some(Key::new(workspace.worktree_number.get().to_string())),
};

/// The worktrees that build on each worktree.
pub const BY_BASE: Index<WorkspaceRow> = Index {
    name: "by_base",
    key: |workspace| (workspace.base_worktree_id.as_ref()).map(|id| Key::new(id.as_str())),
};

/// Each move a workspace's lifecycle makes, as shoal-spaces' lifecycle
/// declares them.
const MOVES: &[(&str, &str)] = &[
    ("preparing", "ready"),
    ("preparing", "failed"),
    ("preparing", "removing"),
    ("ready", "preparing"),
    ("ready", "stopping"),
    ("ready", "removing"),
    ("ready", "reconciling"),
    ("ready", "restoring"),
    ("ready", "updating"),
    ("ready", "failed"),
    ("failed", "preparing"),
    ("failed", "stopping"),
    ("failed", "removing"),
    ("failed", "reconciling"),
    ("failed", "restoring"),
    ("failed", "updating"),
    ("failed", "ready"),
    ("stopping", "ready"),
    ("stopping", "failed"),
    ("removing", "preparing"),
    ("removing", "ready"),
    ("removing", "failed"),
    ("reconciling", "ready"),
    ("reconciling", "failed"),
    ("restoring", "ready"),
    ("restoring", "failed"),
    ("updating", "ready"),
    ("updating", "failed"),
];

/// A workspace as its record keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorkspaceRow {
    pub id: WorktreeId,
    pub repository_id: RepositoryId,
    pub path: PathBuf,
    pub worktree_number: WorktreeNumber,
    pub state: WorkspaceState,
    pub head: StoredHead,
    pub checkout: StoredCheckout,
    /// The worktree whose branch it builds on, while it builds on one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_worktree_id: Option<WorktreeId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setup_finished: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setup_skipped: bool,
    /// The PR whose branch it builds on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builds_on: Option<PullNumber>,
    #[serde(flatten)]
    pub record: StoredWorkspace,
}

impl WorkspaceRow {
    /// Its branch, while it has one.
    pub fn branch(&self) -> Option<&BranchName> {
        match &self.head {
            StoredHead::Branch(branch) => Some(branch),
            StoredHead::Commit { .. } => None,
        }
    }

    /// Its worktree's admin directory in the repository's Git directory,
    /// once known.
    pub fn git_dir(&self) -> Option<&PathBuf> {
        match &self.checkout {
            StoredCheckout::Pending { git_dir, .. } => git_dir.as_ref(),
            StoredCheckout::Created { git_dir, .. } => Some(git_dir),
        }
    }

    /// Its base, once known.
    pub fn base(&self) -> Option<&StoredBase> {
        match &self.checkout {
            StoredCheckout::Pending { base, .. } => base.as_ref(),
            StoredCheckout::Created { base, .. } => Some(base),
        }
    }

    /// Its base, once known, to change.
    pub fn base_mut(&mut self) -> Option<&mut StoredBase> {
        match &mut self.checkout {
            StoredCheckout::Pending { base, .. } => base.as_mut(),
            StoredCheckout::Created { base, .. } => Some(base),
        }
    }

    /// Give it the base `to`.
    pub fn set_base(&mut self, to: StoredBase) {
        match &mut self.checkout {
            StoredCheckout::Pending { base, .. } => *base = Some(to),
            StoredCheckout::Created { base, .. } => *base = to,
        }
    }

    /// Give its worktree the admin directory `to`.
    pub fn set_git_dir(&mut self, to: PathBuf) {
        match &mut self.checkout {
            StoredCheckout::Pending { git_dir, .. } => *git_dir = Some(to),
            StoredCheckout::Created { git_dir, .. } => *git_dir = to,
        }
    }

    /// Record that Git created its worktree, which has its base and admin
    /// directory by then.
    pub fn created(&mut self) -> anyhow::Result<()> {
        if let StoredCheckout::Pending { base, git_dir } = &self.checkout {
            let (Some(base), Some(git_dir)) = (base.clone(), git_dir.clone()) else {
                anyhow::bail!("a created worktree records its base and admin directory");
            };
            self.checkout = StoredCheckout::Created { base, git_dir };
        }
        Ok(())
    }
}

/// A workspace's branch, or the commit it started at without one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StoredHead {
    Branch(BranchName),
    Commit {
        commit: CommitId,
        /// What it was made for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        made_for: Option<StoredMadeFor>,
    },
}

/// What a workspace records of its worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StoredCheckout {
    /// The worktree waits for its creation, whose plan `shoal-spaces`
    /// keeps. Its base and admin directory may already be known.
    Pending {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<StoredBase>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        git_dir: Option<PathBuf>,
    },
    /// Git created the worktree, whose admin directory is `git_dir` in the
    /// repository's Git directory.
    Created { base: StoredBase, git_dir: PathBuf },
}

/// The commit a workspace's diff compares with, and the ref it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredBase {
    pub commit: CommitId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

impl From<Head> for StoredHead {
    fn from(head: Head) -> Self {
        match head {
            Head::Branch(branch) => Self::Branch(branch),
            Head::Commit(StartingCommit { commit, made_for }) => Self::Commit {
                commit,
                made_for: made_for.map(StoredMadeFor::from),
            },
        }
    }
}

impl From<StoredHead> for Head {
    fn from(head: StoredHead) -> Self {
        match head {
            StoredHead::Branch(branch) => Self::Branch(branch),
            StoredHead::Commit { commit, made_for } => Self::Commit(StartingCommit {
                commit,
                made_for: made_for.map(MadeFor::from),
            }),
        }
    }
}

impl From<Checkout> for StoredCheckout {
    fn from(checkout: Checkout) -> Self {
        match checkout {
            Checkout::Pending { base, git_dir } => Self::Pending {
                base: base.map(StoredBase::from),
                git_dir,
            },
            Checkout::Created { base, git_dir } => Self::Created {
                base: base.into(),
                git_dir,
            },
        }
    }
}

impl From<StoredCheckout> for Checkout {
    fn from(checkout: StoredCheckout) -> Self {
        match checkout {
            StoredCheckout::Pending { base, git_dir } => Self::Pending {
                base: base.map(Base::from),
                git_dir,
            },
            StoredCheckout::Created { base, git_dir } => Self::Created {
                base: base.into(),
                git_dir,
            },
        }
    }
}

impl From<Base> for StoredBase {
    fn from(Base { commit, reference }: Base) -> Self {
        Self { commit, reference }
    }
}

impl From<StoredBase> for Base {
    fn from(StoredBase { commit, reference }: StoredBase) -> Self {
        Self { commit, reference }
    }
}

/// What a workspace's record holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredWorkspace {
    #[serde(
        default,
        skip_serializing_if = "shoal_protocol::labels::Labels::is_empty"
    )]
    pub labels: shoal_protocol::labels::Labels,
    /// Why its last lifecycle move failed, such as its setup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The branch its worktree had checked out when Shoal last looked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_branch: Option<BranchName>,
    /// How many times its lifecycle state has changed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub lifecycle_generation: i64,
    /// When the workspace was last active, from which cleanup counts its
    /// idle time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_at: Option<UnixTime>,
    /// What the workspace was copied from, when it is a copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<StoredCopy>,
    /// The identity of its worktree's directory, recorded before Git began
    /// deleting it, which proves what Git leaves there the workspace's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removal_directory: Option<String>,
}

/// What a copy started from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredCopy {
    /// The workspace it copies.
    pub from: SpaceId,
    /// The checkpoint of that workspace it copies; none for its live files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<CheckpointNumber>,
    /// Its own checkpoint of the files it started with.
    pub starting_checkpoint: CheckpointNumber,
    /// The tree of the index it started with.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub index: String,
}

fn is_zero(generation: &i64) -> bool {
    *generation == 0
}

/// The record of the workspace `id`, none for no workspace.
pub fn stored(state: &crate::State, id: &SpaceId) -> Option<StoredWorkspace> {
    Some(crate::spaces::workspace_row(state, id)?.record.clone())
}

#[cfg(test)]
mod tests;
