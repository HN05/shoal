//! The reads of a space's own row and its workspace's that the subsystems
//! share.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row};
use shoal_ids::{
    repository_ids::RepositoryId,
    space_ids::{SpaceId, SpaceNumber},
    worktree_ids::{WorktreeId, WorktreeNumber},
};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_protocol::{model::Workspace, state::WorkspaceState};

use crate::{Read, WORKSPACE_COLUMNS};

/// What a space records of its worktree and workspace lifecycle.
#[derive(Clone, Debug)]
pub struct SpaceFacts {
    pub id: SpaceId,
    pub number: SpaceNumber,
    /// Whether it has a worktree, as a workspace does.
    pub worktree: bool,
    pub repository: Option<RepositoryId>,
    pub name: String,
    /// A workspace's lifecycle state; none for a chat.
    pub state: Option<WorkspaceState>,
    pub setup_finished: bool,
}

impl SpaceFacts {
    /// Whether agents work there now: a chat, or a ready workspace.
    pub fn open(&self) -> bool {
        self.state
            .is_none_or(|state| state == WorkspaceState::Ready)
    }
}

/// What [`space_facts`] reads of a space, before its condition.
const SPACE_FACTS: &str = "SELECT s.id,s.number,w.id IS NOT NULL,s.repository_id,
    s.record AS space_record,w.state,
    COALESCE(w.setup_finished,0)
    FROM spaces s LEFT JOIN workspaces w USING(id)";

fn space_facts(row: &Row<'_>) -> rusqlite::Result<SpaceFacts> {
    Ok(SpaceFacts {
        id: row.get(0)?,
        number: row.get(1)?,
        worktree: row.get(2)?,
        repository: row.get(3)?,
        name: crate::space_records::name(row, "space_record")?.to_string(),
        state: row.get(5)?,
        setup_finished: row.get(6)?,
    })
}

/// SQL true when the space in `column` is one of the spaces Shoal records
/// itself, which no command takes as a space: [`SpaceId::BUILT_IN`].
pub fn built_in(column: &str) -> String {
    let ids = SpaceId::BUILT_IN.map(|id| format!("'{id}'")).join(",");
    format!("({column} IN ({ids}))")
}

/// The facts of every space but the built-in ones, in the order the spaces
/// were recorded.
pub fn all_facts(db: &Connection) -> Result<Vec<SpaceFacts>> {
    Ok(db
        .prepare(&format!(
            "{SPACE_FACTS} WHERE NOT {} ORDER BY s.rowid",
            built_in("s.id")
        ))?
        .query_map([], space_facts)?
        .collect::<rusqlite::Result<_>>()?)
}

/// The facts of the space `id`, while it exists.
pub fn facts(db: &Connection, id: &SpaceId) -> Result<Option<SpaceFacts>> {
    Ok(db
        .query_row(&format!("{SPACE_FACTS} WHERE s.id=?1"), [id], space_facts)
        .optional()?)
}

/// Whether this machine has the space `id`.
pub fn exists(db: &Read<'_>, id: &SpaceId) -> Result<bool> {
    crate::exists(db, "SELECT 1 FROM spaces WHERE id=?1", [id])
}

/// Every space this machine has.
pub fn ids(db: &Read<'_>) -> Result<Vec<SpaceId>> {
    Ok(db
        .prepare("SELECT id FROM spaces")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// What a space records of its number, name and repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    /// None for a built-in space.
    pub number: Option<SpaceNumber>,
    pub name: SpaceName,
    /// None for a chat without one.
    pub repository: Option<RepositoryId>,
}

/// The number, name and repository of the space `id`, while it exists.
pub fn named(db: &Read<'_>, id: &SpaceId) -> Result<Option<Named>> {
    let mut statement =
        db.prepare_cached("SELECT number,record,repository_id FROM spaces WHERE id=?1")?;
    Ok(statement
        .query_row([id], |row| {
            Ok(Named {
                number: row.get(0)?,
                name: crate::space_records::name(row, "record")?,
                repository: row.get(2)?,
            })
        })
        .optional()?)
}

/// Whether a space here holds the number `number`.
pub fn holds_number(db: &Read<'_>, number: SpaceNumber) -> Result<bool> {
    crate::exists(db, "SELECT 1 FROM spaces WHERE number=?1", [number])
}

/// What text for people selects the space `id`: its number while it
/// exists, else its ID, as [`SpaceSelector::shown`] says.
pub fn shown(db: &Connection, id: &SpaceId) -> Result<SpaceSelector> {
    Ok(SpaceSelector::shown(id, number(db, id)?))
}

/// The number of the space `id`, while it exists and has one.
pub fn number(db: &Connection, id: &SpaceId) -> Result<Option<SpaceNumber>> {
    let number = db
        .query_row("SELECT number FROM spaces WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(number.flatten())
}

/// The smallest number that no space here holds, nor a request that
/// outlived the space that made it.
pub fn free_number(db: &Connection) -> Result<SpaceNumber> {
    let held = db
        .prepare("SELECT number FROM space_numbers")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(SpaceNumber::smallest_free(held))
}

/// The smallest number that no worktree here holds.
pub fn free_worktree_number(db: &Connection) -> Result<WorktreeNumber> {
    let held = db
        .prepare("SELECT worktree_number FROM workspaces WHERE worktree_number IS NOT NULL")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(WorktreeNumber::smallest_free(held))
}

/// The number of the worktree `id`, while it exists.
pub fn worktree_number(db: &Connection, id: &WorktreeId) -> Result<Option<WorktreeNumber>> {
    Ok(db
        .query_row(
            "SELECT worktree_number FROM workspaces WHERE id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?)
}

/// The workspace `id`, while it exists.
pub fn find_workspace(db: &Connection, id: &SpaceId) -> Result<Option<Workspace>> {
    Ok(db
        .query_row(
            &format!(
                "SELECT {WORKSPACE_COLUMNS} FROM spaces JOIN workspaces USING(id) WHERE id=?1"
            ),
            [id],
            crate::workspace,
        )
        .optional()?)
}

pub fn is_workspace(db: &Connection, id: &SpaceId) -> Result<bool> {
    crate::exists(db, "SELECT 1 FROM workspaces WHERE id=?1", [id])
}

pub fn is_chat(db: &Connection, id: &SpaceId) -> Result<bool> {
    crate::exists(
        db,
        "SELECT 1 FROM spaces WHERE id=?1 AND id NOT IN (SELECT id FROM workspaces)",
        [id],
    )
}

#[cfg(test)]
mod tests;
