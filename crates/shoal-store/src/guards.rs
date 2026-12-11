//! The checks a change makes in its transaction before it goes ahead.
use shoal_selectors::Selector;
use std::path::Path;

use anyhow::{Result, bail, ensure};
use shoal_ids::{
    repository_ids::RepositoryId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::refusal::{Reason, Refusal};
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::state::WorkspaceState;

use crate::State;
use crate::repositories::{RepositoryState, repository_state};

/// Refuse a new workspace path that contains or lies inside a recorded
/// workspace's path, whether or not that directory still exists.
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

/// Refuse lifecycle changes while the workspace's repository directory moves.
pub fn ensure_no_pending_move(state: &State, workspace_id: &SpaceId) -> Result<()> {
    if !crate::spaces::is_workspace(state, workspace_id) {
        return Ok(());
    }
    match crate::spaces::repository_of(state, workspace_id) {
        Some(repository) => ensure_repository_not_moving(state, &repository),
        None => Ok(()),
    }
}

/// Refuse new users of a repository whose directory is moving.
pub fn ensure_repository_not_moving(state: &State, repository_id: &RepositoryId) -> Result<()> {
    ensure!(
        !repository_moving(state, repository_id),
        "repository move is incomplete; run shoal repo move again"
    );
    Ok(())
}

/// Whether the repository's directory move has begun and not finished.
pub fn repository_moving(state: &State, repository_id: &RepositoryId) -> bool {
    repository_state(state, repository_id) == Some(RepositoryState::Moving)
}

/// Refuse a change to the records of the space `id`, such as its links or
/// threads, while it is a workspace that is not ready; a chat takes one
/// whenever it is recorded.
pub fn require_ready_space(state: &State, id: &SpaceId) -> Result<()> {
    if crate::spaces::is_chat(state, id) {
        return Ok(());
    }
    require_ready(state, id)
}

/// Fail unless the workspace is ready; resources may only change then.
pub fn require_ready(state: &State, workspace_id: &SpaceId) -> Result<()> {
    let (Some(space), Some(workspace)) = (
        crate::spaces::space(state, workspace_id),
        crate::spaces::workspace_row(state, workspace_id),
    ) else {
        bail!("no workspace {workspace_id}");
    };
    match workspace.state {
        WorkspaceState::Ready => Ok(()),
        state => Err(not_ready(
            space.number.unwrap_or_default(),
            workspace_id,
            &space.record.name,
            state,
        )),
    }
}

/// The refusal of a request that needs the workspace ready, naming what to
/// do about it. The daemon's first check and each recheck in a transaction
/// both refuse with it, so the two read alike.
pub fn not_ready(
    number: SpaceNumber,
    id: &SpaceId,
    name: &SpaceName,
    state: WorkspaceState,
) -> anyhow::Error {
    let number = Selector::from(number);
    let remedy = match state {
        WorkspaceState::Failed => {
            format!("shoal status {number} shows why, and shoal setup {number} retries its setup")
        }
        WorkspaceState::Preparing => format!(
            "run the command again once it is ready; shoal status {number} shows how far it got"
        ),
        WorkspaceState::Removing => format!("shoal restore {id} reopens it once it is removed"),
        WorkspaceState::Ready
        | WorkspaceState::Stopping
        | WorkspaceState::Reconciling
        | WorkspaceState::Restoring
        | WorkspaceState::Updating => {
            "run the command again once that operation finishes".to_owned()
        }
    };
    let message = format!("workspace {number} ({name}) is {state}; {remedy}");
    Refusal::new(Reason::NotReady, message).into()
}

/// Whether the repository's removal has begun, which refuses new work in it.
pub fn repository_removing(state: &State, repository_id: &RepositoryId) -> bool {
    repository_state(state, repository_id) == Some(RepositoryState::Removing)
}
