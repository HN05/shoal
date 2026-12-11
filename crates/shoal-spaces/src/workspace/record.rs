//! Writes of a workspace's record, which `shoal-store` declares since its
//! shared reads read it too.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::SpaceEvent;
use shoal_refs::BranchName;
use shoal_store::Write;
use shoal_store::workspace_records::StoredWorkspace;

/// Record that the worktree of the workspace `id` has `branch` checked
/// out, or none, and journal a change of it.
pub(crate) fn observe_branch(
    tx: &Write<'_>,
    id: &SpaceId,
    branch: Option<BranchName>,
) -> Result<()> {
    let mut changed = false;
    update(tx, id, |stored| {
        changed = stored.observed_branch != branch;
        stored.observed_branch = branch;
    })?;
    if changed {
        shoal_store::journal::append(tx, id, SpaceEvent::BranchChanged)?;
    }
    Ok(())
}

/// Change the record of the workspace `id` as `change` does; nothing for
/// no workspace. Returns the record as it then stands.
pub(crate) fn update(
    tx: &Write<'_>,
    id: &SpaceId,
    change: impl FnOnce(&mut StoredWorkspace),
) -> Result<Option<StoredWorkspace>> {
    let mut after = None;
    crate::spaces::records::update_workspace(tx, id, |row| {
        change(&mut row.record);
        after = Some(row.record.clone());
    });
    Ok(after)
}
