//! Writes of a workspace's record, which `shoal-store` declares since its
//! shared reads read it too.
use anyhow::Result;
use rusqlite::params;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::records::Json;
use shoal_store::workspace_records::{StoredWorkspace, WorkspaceRecord, stored};

/// Change the record of the workspace `id` as `change` does; nothing for
/// no workspace. Returns the record as it then stands.
pub(crate) fn update(
    tx: &Write<'_>,
    id: &SpaceId,
    change: impl FnOnce(&mut StoredWorkspace),
) -> Result<Option<StoredWorkspace>> {
    let Some(before) = stored(tx, id)? else {
        return Ok(None);
    };
    let mut after = before.clone();
    change(&mut after);
    if after != before {
        tx.execute(
            "UPDATE workspaces SET record=?2 WHERE id=?1",
            params![id, Json::<WorkspaceRecord>::new(after.clone())],
        )?;
    }
    Ok(Some(after))
}
