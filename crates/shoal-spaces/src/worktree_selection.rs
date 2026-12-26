use anyhow::Result;
use shoal_protocol::model::{WorktreeRef, WorktreeSelector};
use std::path::Path;

use crate::{
    Spaces,
    refusal::{Reason, Refusal},
};

impl Spaces {
    pub fn selected_worktree(&self, selector: &WorktreeSelector) -> Result<WorktreeRef> {
        let state = self.store.state();
        let id = match selector {
            WorktreeSelector::Id(id) => Some(id.clone()),
            WorktreeSelector::Number(number) => (shoal_store::spaces::workspace_rows(&state))
                .find(|row| row.worktree_number == *number)
                .map(|row| row.id.clone()),
        };
        let worktree = id.and_then(|id| crate::accesses::records::worktrees(&state, &[id]).pop());
        worktree.ok_or_else(|| {
            let message = format!("no worktree {selector}; shoal status lists them");
            Refusal::new(Reason::NotFound, message).into()
        })
    }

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
