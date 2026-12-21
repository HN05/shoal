//! `shoal-store` declares the workspace's record, since its shared reads read
//! it too.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::SpaceEvent;
use shoal_refs::BranchName;
use shoal_store::Write;
use shoal_store::workspace_records::StoredWorkspace;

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
