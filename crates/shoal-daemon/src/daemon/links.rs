//! What the daemon keeps of the issues, PRs and CI runs spaces link until
//! it moves into `shoal-links`, and whether a space takes link changes.
mod actions;
mod approvals;
mod elsewhere;
mod interfaces;
pub mod issue;
mod listing;
mod merge_path;
mod merge_review;
mod merge_warning;
mod messages;
mod permissions;
pub mod pr;
pub mod proposals;
mod pushes;
mod raw;
mod reads;
pub(crate) mod records;
mod repositories;
mod revert;
mod routing;
mod runs;
pub(crate) mod space;
mod spaces;
mod states;
pub mod wait;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Read;

use crate::state::WorkspaceState;

/// Refuse changes while the workspace is removed or otherwise in transition,
/// so a removal record taken during removal holds its final links; a chat
/// takes them whenever it runs.
pub(crate) fn ensure_accepts_links(db: &Read<'_>, id: &SpaceId) -> Result<()> {
    if space::is_chat(db, id)? {
        return Ok(());
    }
    crate::daemon::target_checks::linking(state(db, id)?).require()
}

/// Whether the workspace still exists and its state takes link changes now,
/// or the chat still runs.
pub(crate) fn accepts_links(db: &Read<'_>, id: &SpaceId) -> Result<bool> {
    if space::is_chat(db, id)? {
        return Ok(true);
    }
    let state = shoal_store::spaces::workspace_state(db, id)?;
    Ok(state.is_some_and(WorkspaceState::accepts_links))
}

fn state(db: &Read<'_>, id: &SpaceId) -> Result<WorkspaceState> {
    let state = shoal_store::spaces::workspace_state(db, id)?;
    state.ok_or_else(|| anyhow::anyhow!("no workspace {id}"))
}

#[cfg(test)]
mod tests;
