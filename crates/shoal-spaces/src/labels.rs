use anyhow::{Result, ensure};
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::labels::{Change, Owner};

impl crate::Spaces {
    pub async fn edit_worktree_labels(&self, id: WorktreeId, change: Change) -> Result<()> {
        change.check(Owner::Worktree)?;
        self.store
            .write(move |tx| {
                let updated = crate::spaces::records::update_worktree(tx, &id, |row| {
                    change.apply(&mut row.record.labels);
                });
                ensure!(updated, "the worktree no longer exists");
                Ok(())
            })
            .await
    }
}
