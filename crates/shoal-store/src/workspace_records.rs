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
    pub WorkspaceRecord(StoredWorkspace) in workspaces.record;
    samples = tests::workspaces();
}

crate::stored_record! {
    /// Spaces reach it through their access to it.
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

const REPOSITORY: Reference<WorkspaceRow> = Reference::kind::<RepositoryKind>(
    "repository",
    |workspace| Some(Key::new(workspace.repository_id.as_str())),
    OnRemove::Cascade,
);

pub const BY_PATH: Index<WorkspaceRow> = Index {
    name: "by_path",
    key: |workspace| Some(Key::new(workspace.path.to_string_lossy())),
};

pub const BY_WORKTREE_NUMBER: Index<WorkspaceRow> = Index {
    name: "by_worktree_number",
    key: |workspace| Some(Key::new(workspace.worktree_number.get().to_string())),
};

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorkspaceRow {
    pub id: WorktreeId,
    pub repository_id: RepositoryId,
    pub path: PathBuf,
    pub worktree_number: WorktreeNumber,
    pub state: WorkspaceState,
    /// The state an interrupted hold returns it to, for one that changes
    /// nothing in the worktree. None fails it instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub returns_to: Option<WorkspaceState>,
    pub head: StoredHead,
    pub checkout: StoredCheckout,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_worktree_id: Option<WorktreeId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setup_finished: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setup_skipped: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builds_on: Option<PullNumber>,
    #[serde(flatten)]
    pub record: StoredWorkspace,
}

impl WorkspaceRow {
    pub fn branch(&self) -> Option<&BranchName> {
        match &self.head {
            StoredHead::Branch(branch) => Some(branch),
            StoredHead::Commit { .. } => None,
        }
    }

    /// In the repository's Git directory, once known.
    pub fn git_dir(&self) -> Option<&PathBuf> {
        match &self.checkout {
            StoredCheckout::Pending { git_dir, .. } => git_dir.as_ref(),
            StoredCheckout::Created { git_dir, .. } => Some(git_dir),
        }
    }

    pub fn base(&self) -> Option<&StoredBase> {
        match &self.checkout {
            StoredCheckout::Pending { base, .. } => base.as_ref(),
            StoredCheckout::Created { base, .. } => Some(base),
        }
    }

    pub fn base_mut(&mut self) -> Option<&mut StoredBase> {
        match &mut self.checkout {
            StoredCheckout::Pending { base, .. } => base.as_mut(),
            StoredCheckout::Created { base, .. } => Some(base),
        }
    }

    pub fn set_base(&mut self, to: StoredBase) {
        match &mut self.checkout {
            StoredCheckout::Pending { base, .. } => *base = Some(to),
            StoredCheckout::Created { base, .. } => *base = to,
        }
    }

    pub fn set_git_dir(&mut self, to: PathBuf) {
        match &mut self.checkout {
            StoredCheckout::Pending { git_dir, .. } => *git_dir = Some(to),
            StoredCheckout::Created { git_dir, .. } => *git_dir = to,
        }
    }

    /// Its base and admin directory are known by then.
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StoredHead {
    Branch(BranchName),
    Commit {
        commit: CommitId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        made_for: Option<StoredMadeFor>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StoredCheckout {
    /// The plan of its creation is in `shoal-spaces`. Its base and admin
    /// directory may already be known.
    Pending {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<StoredBase>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        git_dir: Option<PathBuf>,
    },
    /// `git_dir` is in the repository's Git directory.
    Created { base: StoredBase, git_dir: PathBuf },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredBase {
    pub commit: CommitId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// The HEAD of a base whose merge moved the workspace to `reference`.
    /// Until the workspace rebases past it, its diff starts there, since a
    /// squash or rebase merge leaves that work outside `reference`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_head: Option<CommitId>,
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
        Self {
            commit,
            reference,
            merged_head: None,
        }
    }
}

impl From<StoredBase> for Base {
    fn from(
        StoredBase {
            commit, reference, ..
        }: StoredBase,
    ) -> Self {
        Self { commit, reference }
    }
}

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
    /// When Shoal last looked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_branch: Option<BranchName>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub lifecycle_generation: i64,
    /// Cleanup counts its idle time from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<StoredCopy>,
    /// The identity of its worktree's directory, recorded before Git began
    /// deleting it, which proves what Git leaves there the workspace's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removal_directory: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredCopy {
    pub from: SpaceId,
    /// None for its live files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<CheckpointNumber>,
    pub starting_checkpoint: CheckpointNumber,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub index: String,
}

fn is_zero(generation: &i64) -> bool {
    *generation == 0
}

pub fn stored(state: &crate::State, id: &SpaceId) -> Option<StoredWorkspace> {
    Some(crate::spaces::workspace_row(state, id)?.record.clone())
}

#[cfg(test)]
mod tests;
