//! The checks a change makes in its transaction before it goes ahead.
use shoal_selectors::Selector;
use std::path::Path;

use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension};
use shoal_ids::{
    repository_ids::RepositoryId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::refusal::{Reason, Refusal};
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::state::WorkspaceState;

use crate::repositories::{RepositoryState, repository_state};
use crate::sql::exists;
use crate::{Read, State};

/// Refuse a new workspace path that contains or lies inside a recorded
/// workspace's path, whether or not that directory still exists.
pub fn ensure_path_unrecorded(db: &Connection, path: &Path) -> Result<()> {
    let recorded = db
        .prepare("SELECT path FROM workspaces")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for other in recorded.iter().map(Path::new) {
        ensure!(
            !path.starts_with(other) && !other.starts_with(path),
            "workspace path overlaps a recorded workspace: {}",
            other.display()
        );
    }
    Ok(())
}

/// Refuse lifecycle changes while the workspace's repository directory moves.
pub fn ensure_no_pending_move(db: &Read<'_>, workspace_id: &SpaceId) -> Result<()> {
    let repository: Option<RepositoryId> = db
        .query_row(
            "SELECT spaces.repository_id FROM spaces JOIN workspaces ON workspaces.id=spaces.id
                WHERE spaces.id=?1",
            [workspace_id],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    match repository {
        Some(repository) => ensure_repository_not_moving(db.state(), &repository),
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

/// Refuse an agent in the space `id` while a recorded move takes it, so its
/// agents never run on two machines.
pub fn ensure_space_not_moving(db: &Connection, id: &SpaceId) -> Result<()> {
    if space_moving(db, id)? {
        let space = crate::spaces::shown(db, id)?;
        let message =
            format!("a move of space {space} is in progress; its agents start where the move ends");
        return Err(Refusal::new(Reason::MoveInProgress, message).into());
    }
    Ok(())
}

/// Whether a recorded move takes the space `id`, as the moved space or one
/// it carries.
pub fn space_moving(db: &Connection, id: &SpaceId) -> Result<bool> {
    exists(db, "SELECT 1 FROM moving_spaces WHERE space_id=?1", [id])
}

/// Refuse a change to the records of the space `id`, such as its links or
/// threads, while it is a workspace that is not ready; a chat takes one
/// whenever it is recorded.
pub fn require_ready_space(db: &Connection, id: &SpaceId) -> Result<()> {
    if crate::spaces::is_chat(db, id)? {
        return Ok(());
    }
    require_ready(db, id)
}

/// Fail unless the workspace is ready; resources may only change then.
pub fn require_ready(db: &Connection, workspace_id: &SpaceId) -> Result<()> {
    let (number, name, state): (SpaceNumber, SpaceName, WorkspaceState) = db.query_row(
        "SELECT s.number, s.record AS space_record, w.state FROM workspaces w
             JOIN spaces s ON s.id=w.id WHERE w.id=?1",
        [workspace_id],
        |row| {
            Ok((
                row.get(0)?,
                crate::space_records::name(row, "space_record")?,
                row.get(2)?,
            ))
        },
    )?;
    match state {
        WorkspaceState::Ready => Ok(()),
        state => Err(not_ready(number, workspace_id, &name, state)),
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
