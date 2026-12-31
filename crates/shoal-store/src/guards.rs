use std::path::Path;

use anyhow::{Result, bail, ensure};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId, worktree_ids::WorktreeId};

use shoal_protocol::target_checks::ready_record;

use crate::State;
use crate::repositories::{RepositoryState, repository_state};

/// Refuses a path that contains or lies inside a recorded worktree's,
/// whether or not that directory still exists.
pub fn ensure_path_unrecorded(state: &State, path: &Path) -> Result<()> {
    for other in crate::spaces::worktree_paths(state) {
        ensure!(
            !path.starts_with(&other) && !other.starts_with(path),
            "workspace path overlaps a recorded workspace: {}",
            other.display()
        );
    }
    Ok(())
}

pub fn ensure_no_pending_move(state: &State, worktree: &WorktreeId) -> Result<()> {
    match crate::spaces::worktree_row(state, worktree) {
        Some(row) => ensure_repository_not_moving(state, &row.repository_id),
        None => Ok(()),
    }
}

pub fn ensure_repository_not_moving(state: &State, repository_id: &RepositoryId) -> Result<()> {
    ensure!(
        !repository_moving(state, repository_id),
        "repository move is incomplete; run shoal repo move again"
    );
    Ok(())
}

pub fn repository_moving(state: &State, repository_id: &RepositoryId) -> bool {
    repository_state(state, repository_id) == Some(RepositoryState::Moving)
}

/// A chat takes one whenever it is recorded.
pub fn require_ready_space(state: &State, id: &SpaceId) -> Result<()> {
    if crate::spaces::lacks_worktree(state, id) {
        return Ok(());
    }
    require_ready(state, id)
}

/// Resources may only change then.
pub fn require_ready(state: &State, workspace_id: &SpaceId) -> Result<()> {
    let (Some(space), Some(workspace)) = (
        crate::spaces::space(state, workspace_id),
        crate::spaces::workspace_row(state, workspace_id),
    ) else {
        bail!("no workspace {workspace_id}");
    };
    ready_record(
        space.number.unwrap_or_default(),
        workspace_id,
        &space.record.name,
        workspace.state,
    )
    .require()
}

pub use shoal_protocol::target_checks::not_ready;

pub fn repository_removing(state: &State, repository_id: &RepositoryId) -> bool {
    repository_state(state, repository_id) == Some(RepositoryState::Removing)
}
