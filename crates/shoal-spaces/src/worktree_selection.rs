//! Finding the worktree a request names: by its selector, or as the one
//! that contains a directory.
use anyhow::{Context as _, Result};
use shoal_protocol::model::{WorktreeRef, WorktreeSelector};
use std::path::Path;

use crate::Spaces;

impl Spaces {
    /// The worktree `selector` names.
    pub fn selected_worktree(&self, selector: &WorktreeSelector) -> Result<WorktreeRef> {
        let state = self.store.state();
        let id = match selector {
            WorktreeSelector::Id(id) => Some(id.clone()),
            WorktreeSelector::Number(number) => (shoal_store::spaces::workspace_rows(&state))
                .find(|row| row.worktree_number == *number)
                .map(|row| row.id.clone()),
        };
        (id.and_then(|id| crate::accesses::records::worktrees(&state, &[id]).pop()))
            .with_context(|| format!("no worktree {selector}; shoal status lists them"))
    }

    /// The innermost worktree that contains `directory`.
    pub fn worktree_containing(&self, directory: &Path) -> Option<WorktreeRef> {
        let state = self.store.state();
        let innermost = (shoal_store::spaces::workspace_rows(&state))
            .filter(|row| directory.starts_with(&row.path))
            .max_by_key(|row| row.path.components().count())?;
        crate::accesses::records::worktrees(&state, std::slice::from_ref(&innermost.id)).pop()
    }
}

#[cfg(test)]
mod tests;
