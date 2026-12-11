//! The column of `workspaces` that keeps a pending worktree's plan as its
//! record.
use anyhow::{Context as _, Result, bail};
use rusqlite::{OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{checkpoint_numbers::CheckpointNumber, space_ids::SpaceId};
use shoal_refs::CommitId;
use shoal_store::Read;
use shoal_store::Write;
use shoal_store::records::Json;
use std::path::PathBuf;

use super::{PendingBase, PendingSource, PendingWorktree};
use crate::config::modes::ModeName;
use crate::git::existing_branch::Branch;

shoal_store::stored_record! {
    /// A pending worktree's plan, as its workspace's row keeps it.
    pub(in crate::workspace) PendingPlanRecord(StoredPendingPlan) in workspaces.pending_plan;
    samples = tests::samples();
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

/// What a query selects to read a plan.
pub(super) const COLUMNS: &str = "pending_plan";

/// The column value that keeps `plan`; none for a workspace whose worktree
/// exists.
pub(in crate::workspace) fn plan_column(
    plan: Option<&PendingWorktree>,
) -> Option<Json<PendingPlanRecord>> {
    let PendingWorktree {
        source,
        git_profile,
        mode,
    } = plan?;
    Some(Json::new(StoredPendingPlan {
        source: StoredSource::of(source),
        git_profile: git_profile.clone(),
        mode: mode.clone(),
    }))
}

/// None for a workspace whose worktree exists.
pub(super) fn plan(row: &Row<'_>) -> rusqlite::Result<Option<PendingWorktree>> {
    let Some(plan) = row.get::<_, Option<Json<PendingPlanRecord>>>("pending_plan")? else {
        return Ok(None);
    };
    let StoredPendingPlan {
        source,
        git_profile,
        mode,
    } = plan.into_inner();
    let source = source.source().map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, error.into())
    })?;
    Ok(Some(PendingWorktree {
        source,
        git_profile,
        mode,
    }))
}

/// None for a workspace whose worktree exists.
pub(super) fn read(db: &Read<'_>, id: &SpaceId) -> Result<Option<PendingWorktree>> {
    Ok(db.query_row(
        &format!("SELECT {COLUMNS} FROM workspaces WHERE id=?1"),
        [id],
        plan,
    )?)
}

/// None for a workspace whose worktree exists, and for one that is gone.
pub(super) fn read_if_any(db: &Read<'_>, id: &SpaceId) -> Result<Option<PendingWorktree>> {
    Ok(db
        .query_row(
            &format!("SELECT {COLUMNS} FROM workspaces WHERE id=?1"),
            [id],
            plan,
        )
        .optional()?
        .flatten())
}

pub(super) fn write(db: &Write<'_>, id: &SpaceId, plan: &PendingWorktree) -> Result<()> {
    db.execute(
        "UPDATE workspaces SET pending_plan=?2 WHERE id=?1",
        params![id, plan_column(Some(plan))],
    )?;
    crate::spaces::records::put_records(db, id)
}

/// What a plan's record holds.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(in crate::workspace) struct StoredPendingPlan {
    source: StoredSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    git_profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<ModeName>,
}

/// A plan's source: its kind, and the fields sources of that kind take.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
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
