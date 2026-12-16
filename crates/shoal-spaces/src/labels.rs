use anyhow::{Result, ensure};
use shoal_ids::{space_ids::SpaceId, worktree_ids::WorktreeId};
use shoal_protocol::labels::{Change, Owner};
use shoal_protocol::refusal::{Reason, Refusal};
use shoal_store::State;

impl crate::Spaces {
    pub async fn edit_worktree_labels(&self, id: WorktreeId, change: Change) -> Result<()> {
        change.check(Owner::Worktree)?;
        self.store
            .write(move |tx| {
                let state = tx.state();
                for space in shoal_store::spaces::working_in(&state, &id) {
                    ensure_editable(&state, &space.id)?;
                }
                let updated = crate::spaces::records::update_worktree(tx, &id, |row| {
                    change.apply(&mut row.record.labels);
                });
                ensure!(updated, "the worktree no longer exists");
                Ok(())
            })
            .await
    }
}

pub(crate) fn ensure_editable(state: &State, id: &SpaceId) -> Result<()> {
    if crate::spaces::export::records::taken::moving(state, id) {
        let space = shoal_store::spaces::shown(state, id);
        return Err(Refusal::new(
            Reason::MoveInProgress,
            format!("space {space} is moving. Retry the label edit after the move finishes"),
        )
        .into());
    }
    Ok(())
}
