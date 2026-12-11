//! A workspace as its records hold it, as its rows held it, and what a
//! workspace at a commit was made for.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::numbers::PullNumber;
use shoal_protocol::model::{MadeFor, Workspace};

use anyhow::Context;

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

#[cfg(test)]
mod tests;
