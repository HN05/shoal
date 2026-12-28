use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::conversion_status::ConversionStatus;
use crate::model::{
    Access, CheckoutSync, CopiedFrom, Head, PreparationWait, QueuedJob, RepositoryPart, Space,
    SpaceRef, WorktreeAccess, WrittenWorktree,
};
use crate::running_units::RunningUnit;
use crate::status::{SpaceDetail, SpaceStatus, WorktreeStatus};

/// What a space records of itself that neither its status line, a relation
/// nor a section shows, which its overview lists under its status line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SpaceFields {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<SpaceRef>,
    /// The worktrees it reads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reads: Vec<WorktreeAccess>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disposable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<Box<WorktreeFields>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversion: Option<ConversionStatus>,
    /// The daemon's work for it that runs now, the oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub running_units: Vec<RunningUnit>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WorktreeFields {
    pub path: PathBuf,
    #[serde(flatten)]
    pub head: Head,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copied_from: Option<CopiedFrom>,
    /// The worktree whose branch this one builds on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_worktree: Option<WrittenWorktree>,
    /// The worktrees that build on this one's branch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stacked_worktrees: Vec<WrittenWorktree>,
    /// The spaces that read this worktree.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readers: Vec<SpaceRef>,
    pub setup: Setup,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<Box<QueuedJob>>,
    /// When the repository's default branch last synced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<CheckoutSync>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum Setup {
    Skipped,
    Finished,
    Waiting { waits: PreparationWait },
    Running,
}

impl SpaceFields {
    pub fn of(status: &SpaceStatus) -> Self {
        let (space, worktree) = match &status.space {
            SpaceDetail::Workspace(worktree) => (
                Self::of_space(&worktree.workspace),
                Some(Box::new(WorktreeFields::of(worktree))),
            ),
            SpaceDetail::Chat { chat } => (Self::of_space(chat), None),
        };
        Self {
            worktree,
            conversion: status.conversion.clone(),
            running_units: status.running_units.clone(),
            ..space
        }
    }

    fn of_space<R: RepositoryPart>(space: &Space<R>) -> Self {
        Self {
            parent: (space.parent.clone()).filter(|parent| !parent.id.is_root()),
            reads: (space.accesses.iter())
                .filter(|access| access.access == Access::Read)
                .cloned()
                .collect(),
            disposable: space.disposable,
            worktree: None,
            conversion: None,
            running_units: Vec::new(),
        }
    }
}

impl WorktreeFields {
    fn of(status: &WorktreeStatus) -> Self {
        let workspace = &status.workspace;
        let setup = match (workspace.setup_skipped, status.setup_finished) {
            (true, _) => Setup::Skipped,
            (false, true) => Setup::Finished,
            (false, false) => match &workspace.preparation_waits {
                Some(waits) => Setup::Waiting {
                    waits: waits.clone(),
                },
                None => Setup::Running,
            },
        };
        Self {
            path: workspace.path.clone(),
            head: workspace.head.clone(),
            copied_from: workspace.copied_from.clone(),
            base_worktree: workspace.base_worktree.clone(),
            stacked_worktrees: workspace.stacked_worktrees.clone(),
            readers: status.readers.clone(),
            setup,
            job: workspace.job.clone(),
            sync: status.sync.clone(),
            error: workspace.error.clone(),
        }
    }
}
