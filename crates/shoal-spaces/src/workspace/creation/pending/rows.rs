//! The record that keeps a pending worktree's plan, which goes with the
//! worktree.
use anyhow::{Context as _, Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    checkpoint_numbers::CheckpointNumber, space_ids::SpaceId, worktree_ids::WorktreeId,
};
use shoal_refs::CommitId;
use shoal_store::kinds::{OnRemove, Reference};
#[cfg(test)]
use shoal_store::workspace_records::StoredBase;
use shoal_store::workspace_records::WorkspaceKind;
use shoal_store::{Key, State, Write};
use std::path::PathBuf;

use super::{PendingBase, PendingSource, PendingWorktree};
use crate::config::modes::ModeName;
use crate::git::existing_branch::Branch;

shoal_store::stored_record! {
    /// A pending worktree's plan, which the worktree keeps until Git
    /// creates it.
    pub(crate) PendingPlanKind(PlanRow) kind pending_plans {
        const REFERENCES: &'static [Reference<PlanRow>] = &[Reference::kind::<WorkspaceKind>(
            "worktree",
            |plan| Some(Key::new(plan.worktree_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(plan: &PlanRow) -> Key {
            Key::new(plan.worktree_id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = PlanWriter;
    samples = tests::rows();
}

shoal_store::stored_record! {
    /// A pending worktree's plan, as its workspace's row keeps it until the
    /// plans move into their records.
    pub(in crate::workspace) PendingPlanRecord(StoredPendingPlan) in workspaces.pending_plan;
    samples = tests::samples();
}

/// A pending worktree's plan, as its record keeps it.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(crate) struct PlanRow {
    worktree_id: WorktreeId,
    #[serde(flatten)]
    plan: StoredPendingPlan,
}

shoal_states::states!(
    /// The kind of source a pending worktree is created from, such as the
    /// removal checkpoint a restore creates it from.
    SourceKind {
        New => "new",
        Existing => "existing",
        Commit => "commit",
        Copy => "copy",
        Restore => "restore",
        Outside => "outside",
    }
);

/// The plan of the pending worktree of the workspace `id`; none once the
/// worktree exists or the workspace is gone.
pub(super) fn read(state: &State, id: &SpaceId) -> Result<Option<PendingWorktree>> {
    match shoal_store::spaces::worktree_of(state, id) {
        Some(worktree) => read_worktree(state, &worktree),
        None => Ok(None),
    }
}

/// The plan of the pending worktree `id`; none once it exists or went.
pub(super) fn read_worktree(state: &State, id: &WorktreeId) -> Result<Option<PendingWorktree>> {
    let plan = state.get::<PendingPlanKind>(&Key::new(id.as_str()));
    plan.map(|row| row.plan.worktree()).transpose()
}

/// The plans of the pending worktrees of the repository `repository`.
pub(super) fn of_repository(
    state: &State,
    repository: &shoal_ids::repository_ids::RepositoryId,
) -> Result<Vec<PendingWorktree>> {
    (shoal_store::spaces::workspace_rows_of(state, repository).into_iter())
        .filter_map(|workspace| shoal_store::spaces::worker(state, workspace))
        .filter_map(|space| read(state, &space.id).transpose())
        .collect()
}

/// Keep `plan` as the plan of the pending worktree of the workspace `id`.
pub(super) fn write(db: &Write<'_>, id: &SpaceId, plan: &PendingWorktree) -> Result<()> {
    let worktree = shoal_store::spaces::worktree_of(&db.state(), id)
        .context("the workspace has no worktree")?;
    put(db, &worktree, plan);
    Ok(())
}

/// Give the workspace `id` the plan of a new worktree without a base, as
/// a creation cut short before Git made its admin directory leaves it,
/// with the base `base` it recorded, if any.
#[cfg(test)]
pub(crate) fn cut_short(db: &Write<'_>, id: &SpaceId, base: Option<StoredBase>) -> Result<()> {
    crate::spaces::records::update_workspace(db, id, |row| {
        row.checkout = shoal_store::workspace_records::StoredCheckout::Pending {
            base,
            git_dir: None,
        };
    });
    let plan = PendingWorktree {
        source: PendingSource::New {
            base: None,
            files: None,
        },
        git_profile: None,
        mode: None,
    };
    write(db, id, &plan)
}

/// Put `plan` as the record of the plan of the worktree `id`, whose
/// record exists.
pub(in crate::workspace) fn put(db: &Write<'_>, id: &WorktreeId, plan: &PendingWorktree) {
    let row = PlanRow {
        worktree_id: id.clone(),
        plan: StoredPendingPlan::of(plan),
    };
    db.put(&PlanWriter::new(), row);
}

/// Forget the plan of the workspace `id`, whose worktree Git created.
pub(in crate::workspace) fn forget(db: &Write<'_>, id: &WorktreeId) {
    db.remove(&PlanWriter::new(), &Key::new(id.as_str()));
}

/// What a plan's record holds.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredPendingPlan {
    source: StoredSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    git_profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<ModeName>,
}

/// A plan's source: its kind, and the fields sources of that kind take.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct StoredSource {
    kind: SourceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checkpoint: Option<CheckpointNumber>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    files: Option<CommitId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    branch: Option<Branch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    head: Option<CommitId>,
    /// A copy's source, or the space whose branch is a branch's base.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workspace: Option<SpaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<PathBuf>,
}

impl StoredPendingPlan {
    /// The record of `plan`.
    fn of(plan: &PendingWorktree) -> Self {
        Self {
            source: StoredSource::of(&plan.source),
            git_profile: plan.git_profile.clone(),
            mode: plan.mode.clone(),
        }
    }

    /// The plan this record keeps.
    fn worktree(&self) -> Result<PendingWorktree> {
        Ok(PendingWorktree {
            source: self.source.clone().source()?,
            git_profile: self.git_profile.clone(),
            mode: self.mode.clone(),
        })
    }
}

impl StoredSource {
    /// The record of `source`.
    fn of(source: &PendingSource) -> Self {
        let none = |kind| Self {
            kind,
            checkpoint: None,
            base: None,
            files: None,
            branch: None,
            head: None,
            workspace: None,
            path: None,
        };
        match source.clone() {
            PendingSource::New { base, files } => {
                let (base, workspace) = stored_base(base);
                Self {
                    base,
                    files,
                    workspace,
                    ..none(SourceKind::New)
                }
            }
            PendingSource::Existing { branch, base } => {
                let (base, workspace) = stored_base(base);
                Self {
                    branch: Some(branch),
                    base,
                    workspace,
                    ..none(SourceKind::Existing)
                }
            }
            PendingSource::Commit { head } => Self {
                head: Some(head),
                ..none(SourceKind::Commit)
            },
            PendingSource::Copy {
                workspace,
                checkpoint,
            } => Self {
                workspace: Some(workspace),
                checkpoint,
                ..none(SourceKind::Copy)
            },
            PendingSource::Restore { checkpoint, base } => Self {
                checkpoint: Some(checkpoint),
                base,
                ..none(SourceKind::Restore)
            },
            PendingSource::Outside { path } => Self {
                path: Some(path),
                ..none(SourceKind::Outside)
            },
        }
    }

    /// The source this record keeps.
    fn source(self) -> Result<PendingSource> {
        let Self {
            kind,
            checkpoint,
            base,
            files,
            branch,
            head,
            workspace,
            path,
        } = self;
        let missing = |field: &str| format!("a pending {kind} source names no {field}");
        Ok(match kind {
            SourceKind::New => PendingSource::New {
                base: pending_base(kind, base, workspace)?,
                files,
            },
            SourceKind::Existing => PendingSource::Existing {
                branch: branch.with_context(|| missing("branch"))?,
                base: pending_base(kind, base, workspace)?,
            },
            SourceKind::Commit => PendingSource::Commit {
                head: head.with_context(|| missing("head"))?,
            },
            SourceKind::Copy => PendingSource::Copy {
                workspace: workspace.with_context(|| missing("workspace"))?,
                checkpoint,
            },
            SourceKind::Restore => PendingSource::Restore {
                checkpoint: checkpoint.with_context(|| missing("checkpoint"))?,
                base,
            },
            SourceKind::Outside => PendingSource::Outside {
                path: path.with_context(|| missing("path"))?,
            },
        })
    }
}

/// A base's record: a ref in `base`, or a space in `workspace`.
fn stored_base(base: Option<PendingBase>) -> (Option<String>, Option<SpaceId>) {
    match base {
        Some(PendingBase::Ref(base)) => (Some(base), None),
        Some(PendingBase::Space(space)) => (None, Some(space)),
        None => (None, None),
    }
}

/// The base a `kind` source's record keeps, which names a ref or a space.
fn pending_base(
    kind: SourceKind,
    base: Option<String>,
    space: Option<SpaceId>,
) -> Result<Option<PendingBase>> {
    Ok(match (base, space) {
        (Some(_), Some(_)) => bail!("a pending {kind} source names both a base and a base space"),
        (Some(base), None) => Some(PendingBase::Ref(base)),
        (None, Some(space)) => Some(PendingBase::Space(space)),
        (None, None) => None,
    })
}

#[cfg(test)]
mod tests;
