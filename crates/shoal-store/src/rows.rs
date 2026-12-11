//! The workspace row mapper, the columns it reads and what a workspace at a
//! commit was made for.
use std::path::PathBuf;

use rusqlite::Row;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::numbers::PullNumber;
use shoal_protocol::model::{Base, Checkout, Head, MadeFor, StartingCommit, Workspace};
use shoal_refs::CommitId;

use anyhow::Context;

use crate::records::Json;
use crate::space_records::SpaceRow;
use crate::workspace_records::WorkspaceRow;

crate::stored_record! {
    /// What a workspace at a commit was created for, as its row keeps it.
    pub MadeForRecord(StoredMadeFor) in workspaces.made_for;
    samples = tests::made_for();
}

/// What a workspace at a commit was created for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StoredMadeFor {
    /// A branch or tag, by the name it was given.
    Ref(String),
    /// A PR's head, by its number.
    Pr(PullNumber),
}

impl From<MadeFor> for StoredMadeFor {
    fn from(made_for: MadeFor) -> Self {
        match made_for {
            MadeFor::Ref(name) => Self::Ref(name),
            MadeFor::Pr(number) => Self::Pr(number),
        }
    }
}

impl From<StoredMadeFor> for MadeFor {
    fn from(made_for: StoredMadeFor) -> Self {
        match made_for {
            StoredMadeFor::Ref(name) => Self::Ref(name),
            StoredMadeFor::Pr(number) => Self::Pr(number),
        }
    }
}

/// The column value of what a workspace at a commit was `made_for`.
pub fn made_for_column(made_for: Option<&MadeFor>) -> Option<Json<MadeForRecord>> {
    (made_for.cloned()).map(|made_for| Json::new(made_for.into()))
}

/// What a query of `spaces` joined with `workspaces` selects to read a
/// workspace with [`workspace`].
pub const WORKSPACE_COLUMNS: &str = "id,number,repository_id,spaces.record AS space_record,workspaces.record AS workspace_record,narrowing,path,branch,start_commit,made_for,state,base_commit,base_ref,git_dir,pending_plan,setup_skipped,disposable,builds_on,worktree_number";

pub fn workspace(row: &Row<'_>) -> rusqlite::Result<Workspace> {
    let space = crate::space_records::stored(row, "space_record")?;
    let mut workspace = Workspace::record(
        row.get("id")?,
        row.get("repository_id")?,
        space.name,
        PathBuf::from(row.get::<_, String>("path")?),
        head(row)?,
        row.get("state")?,
    );
    workspace.number = row.get("number")?;
    workspace.identify_worktree(row.get("worktree_number")?);
    workspace.started_at = space.created_at;
    workspace.mode = space.mode;
    workspace.hidden = space.hidden;
    workspace.narrowing = crate::narrowing(row, "narrowing")?;
    workspace.error = (row
        .get::<_, Json<crate::workspace_records::WorkspaceRecord>>("workspace_record")?)
    .into_inner()
    .error;
    workspace.checkout = checkout(row)?;
    workspace.setup_skipped = row.get("setup_skipped")?;
    workspace.disposable = row.get("disposable")?;
    workspace.builds_on = row.get("builds_on")?;
    Ok(workspace)
}

/// The workspace whose space's record is `space` and whose own is
/// `workspace`.
pub fn workspace_of(space: &SpaceRow, workspace: &WorkspaceRow) -> anyhow::Result<Workspace> {
    let repository = (space.repository_id.clone())
        .with_context(|| format!("workspace {} has no repository", space.id))?;
    let mut recorded = Workspace::record(
        space.id.clone(),
        repository,
        space.record.name.clone(),
        workspace.path.clone(),
        workspace.head.clone().into(),
        workspace.state,
    );
    recorded.number = space.number.unwrap_or_default();
    recorded.identify_worktree(workspace.worktree_number);
    recorded.started_at = space.record.created_at;
    recorded.mode = space.record.mode.clone();
    recorded.hidden = space.record.hidden;
    recorded.narrowing = crate::narrowings::assigned(space.narrowing.clone())?;
    recorded.error = workspace.record.error.clone();
    recorded.checkout = workspace.checkout.clone().into();
    recorded.setup_skipped = workspace.setup_skipped;
    recorded.disposable = space.disposable;
    recorded.builds_on = workspace.builds_on;
    Ok(recorded)
}

/// A workspace's branch, or the commit it started at without one, from its
/// row, which holds exactly one of them.
pub(crate) fn head(row: &Row<'_>) -> rusqlite::Result<Head> {
    let conversion = |error: Box<dyn std::error::Error + Send + Sync>| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, error)
    };
    let made_for = (row.get::<_, Option<Json<MadeForRecord>>>("made_for")?)
        .map(|made_for| made_for.into_inner().into());
    match (
        row.get("branch")?,
        row.get::<_, Option<String>>("start_commit")?,
    ) {
        (Some(branch), None) if made_for.is_none() => Ok(Head::Branch(branch)),
        (None, Some(commit)) => Ok(Head::Commit(StartingCommit {
            commit: commit.into(),
            made_for,
        })),
        _ => Err(conversion(
            "a workspace row holds exactly one of a branch and a starting commit".into(),
        )),
    }
}

/// What a workspace's row records of its worktree: pending while it holds
/// the plan of its creation, else created, which the table refuses without
/// a base and admin directory.
pub(crate) fn checkout(row: &Row<'_>) -> rusqlite::Result<Checkout> {
    let base = match row.get::<_, Option<CommitId>>("base_commit")? {
        Some(commit) => Some(Base {
            commit,
            reference: row.get("base_ref")?,
        }),
        None => None,
    };
    let git_dir = row.get::<_, Option<String>>("git_dir")?.map(PathBuf::from);
    match (row.get::<_, Option<String>>("pending_plan")?, base, git_dir) {
        (Some(_), base, git_dir) => Ok(Checkout::Pending { base, git_dir }),
        (None, Some(base), Some(git_dir)) => Ok(Checkout::Created { base, git_dir }),
        (None, ..) => Err(rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Null,
            "a created workspace's row holds its base and admin directory".into(),
        )),
    }
}

#[cfg(test)]
mod tests;
