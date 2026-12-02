//! The columns of `workspaces` that keep a pending worktree's plan: the
//! kind of its source and the checkpoint the source names, which queries
//! read, and the record of the rest.
use anyhow::{Context as _, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{checkpoint_numbers::CheckpointNumber, space_ids::SpaceId};
use shoal_refs::CommitId;
use shoal_store::Write;
use shoal_store::records::Json;
use std::path::PathBuf;

use super::{PendingSource, PendingWorktree};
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
pub(super) const COLUMNS: &str = "pending_plan,pending_source,pending_checkpoint";

/// The columns [`COLUMNS`] names; none for a workspace whose worktree
/// exists.
#[derive(Default)]
pub(in crate::workspace) struct PlanColumns {
    pub plan: Option<Json<PendingPlanRecord>>,
    pub source: Option<SourceKind>,
    pub checkpoint: Option<CheckpointNumber>,
}

impl PlanColumns {
    pub(in crate::workspace) fn of(plan: Option<&PendingWorktree>) -> Self {
        let Some(PendingWorktree {
            source,
            git_profile,
            mode,
        }) = plan
        else {
            return Self::default();
        };
        let (source, kind, checkpoint) = StoredSource::split(source);
        let plan = StoredPendingPlan {
            source,
            git_profile: git_profile.clone(),
            mode: mode.clone(),
        };
        Self {
            plan: Some(Json::new(plan)),
            source: Some(kind),
            checkpoint,
        }
    }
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
    let kind: Option<SourceKind> = row.get("pending_source")?;
    let source = (kind.context("a pending plan names the kind of its source"))
        .and_then(|kind| source.source(kind, row.get("pending_checkpoint")?))
        .map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, error.into())
        })?;
    Ok(Some(PendingWorktree {
        source,
        git_profile,
        mode,
    }))
}

/// None for a workspace whose worktree exists.
pub(super) fn read(db: &Connection, id: &SpaceId) -> Result<Option<PendingWorktree>> {
    Ok(db.query_row(
        &format!("SELECT {COLUMNS} FROM workspaces WHERE id=?1"),
        [id],
        plan,
    )?)
}

/// None for a workspace whose worktree exists, and for one that is gone.
pub(super) fn read_if_any(db: &Connection, id: &SpaceId) -> Result<Option<PendingWorktree>> {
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
    let columns = PlanColumns::of(Some(plan));
    db.execute(
        "UPDATE workspaces SET pending_plan=?2,pending_source=?3,pending_checkpoint=?4
            WHERE id=?1",
        params![id, columns.plan, columns.source, columns.checkpoint],
    )?;
    Ok(())
}

/// What a plan's record holds: each field no column holds.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(in crate::workspace) struct StoredPendingPlan {
    source: StoredSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    git_profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<ModeName>,
}

/// The fields of a plan's source that sources of its kind take, besides
/// the checkpoint a column holds.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
struct StoredSource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    files: Option<CommitId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    branch: Option<Branch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    head: Option<CommitId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workspace: Option<SpaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<PathBuf>,
}

impl StoredSource {
    /// The record of `source`, its kind and the checkpoint it names.
    fn split(source: &PendingSource) -> (Self, SourceKind, Option<CheckpointNumber>) {
        let none = Self::default();
        match source.clone() {
            PendingSource::New { base, files } => (
                Self {
                    base,
                    files,
                    ..none
                },
                SourceKind::New,
                None,
            ),
            PendingSource::Existing { branch, base } => (
                Self {
                    branch: Some(branch),
                    base,
                    ..none
                },
                SourceKind::Existing,
                None,
            ),
            PendingSource::Commit { head } => (
                Self {
                    head: Some(head),
                    ..none
                },
                SourceKind::Commit,
                None,
            ),
            PendingSource::Copy {
                workspace,
                checkpoint,
            } => (
                Self {
                    workspace: Some(workspace),
                    ..none
                },
                SourceKind::Copy,
                checkpoint,
            ),
            PendingSource::Restore { checkpoint, base } => {
                (Self { base, ..none }, SourceKind::Restore, Some(checkpoint))
            }
            PendingSource::Outside { path } => (
                Self {
                    path: Some(path),
                    ..none
                },
                SourceKind::Outside,
                None,
            ),
        }
    }

    /// The source of `kind` this record keeps, naming `checkpoint`.
    fn source(
        self,
        kind: SourceKind,
        checkpoint: Option<CheckpointNumber>,
    ) -> Result<PendingSource> {
        let Self {
            base,
            files,
            branch,
            head,
            workspace,
            path,
        } = self;
        let missing = |field: &str| format!("a pending {kind} source names no {field}");
        Ok(match kind {
            SourceKind::New => PendingSource::New { base, files },
            SourceKind::Existing => PendingSource::Existing {
                branch: branch.with_context(|| missing("branch"))?,
                base,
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

#[cfg(test)]
mod tests;
