//! The reads of a space's own row and its workspace's that the subsystems
//! share.
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row};
use shoal_ids::{
    repository_ids::RepositoryId,
    space_ids::{SpaceId, SpaceNumber},
    worktree_ids::{WorktreeId, WorktreeNumber},
};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_protocol::time::UnixTime;
use shoal_protocol::{model::Workspace, state::WorkspaceState};

use crate::among::Among;
use crate::records::Json;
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
    pub created_at: UnixTime,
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
    let stored = crate::space_records::stored(row, "space_record")?;
    Ok(SpaceFacts {
        id: row.get(0)?,
        number: row.get(1)?,
        worktree: row.get(2)?,
        repository: row.get(3)?,
        name: stored.name.to_string(),
        created_at: stored.created_at,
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
pub fn all_facts(db: &Read<'_>) -> Result<Vec<SpaceFacts>> {
    Ok(db
        .prepare(&format!(
            "{SPACE_FACTS} WHERE NOT {} ORDER BY s.rowid",
            built_in("s.id")
        ))?
        .query_map([], space_facts)?
        .collect::<rusqlite::Result<_>>()?)
}

/// The facts of the space `id`, while it exists.
pub fn facts(db: &Read<'_>, id: &SpaceId) -> Result<Option<SpaceFacts>> {
    Ok(db
        .query_row(&format!("{SPACE_FACTS} WHERE s.id=?1"), [id], space_facts)
        .optional()?)
}

/// The facts of each space of the repository `repository`, in the order
/// the spaces were recorded.
pub fn facts_of_repository(db: &Read<'_>, repository: &RepositoryId) -> Result<Vec<SpaceFacts>> {
    Ok(db
        .prepare_cached(&repository_facts_query())?
        .query_map([repository], space_facts)?
        .collect::<rusqlite::Result<_>>()?)
}

/// The numbers the spaces here hold.
pub fn numbers_held(db: &Read<'_>) -> Result<HashSet<SpaceNumber>> {
    Ok(db
        .prepare("SELECT number FROM spaces WHERE number IS NOT NULL")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Whether a workspace's worktree is at `path`.
pub fn has_worktree_at(db: &Read<'_>, path: &Path) -> Result<bool> {
    crate::exists(
        db,
        "SELECT 1 FROM workspaces WHERE path=?1",
        [path.to_string_lossy()],
    )
}

/// The workspace the workspace `id` builds on, while it builds on one.
pub fn base_workspace(db: &Read<'_>, id: &SpaceId) -> Result<Option<SpaceId>> {
    let base = db
        .query_row(
            "SELECT base_workspace_id FROM workspaces WHERE id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(base.flatten())
}

/// Whether the workspace `workspace` is `on` or builds on it, through each
/// base in turn. A line of bases that leads back into itself ends the walk.
pub fn builds_on(db: &Read<'_>, workspace: &SpaceId, on: &SpaceId) -> Result<bool> {
    let mut line = vec![workspace.clone()];
    while line.last() != Some(on) {
        let at = line.last().expect("the line starts at the workspace");
        match base_workspace(db, at)? {
            Some(next) if !line.contains(&next) => line.push(next),
            _ => return Ok(false),
        }
    }
    Ok(true)
}

/// Each workspace that builds on another, with that base workspace.
pub fn bases(db: &Read<'_>) -> Result<Vec<(SpaceId, SpaceId)>> {
    Ok(db
        .prepare("SELECT id,base_workspace_id FROM workspaces WHERE base_workspace_id IS NOT NULL")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// What [`facts_of_repository`] reads, which the index of the spaces'
/// repositories serves.
fn repository_facts_query() -> String {
    format!("{SPACE_FACTS} WHERE s.repository_id=?1 ORDER BY s.rowid")
}

/// The path of each workspace's worktree.
pub fn worktree_paths(db: &Read<'_>) -> Result<Vec<PathBuf>> {
    let paths = db
        .prepare("SELECT path FROM workspaces")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(paths.into_iter().map(PathBuf::from).collect())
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

/// The repository of the space `id`, while it exists and has one.
pub fn repository_of(db: &Read<'_>, id: &SpaceId) -> Result<Option<RepositoryId>> {
    Ok(named(db, id)?.and_then(|named| named.repository))
}

/// Whether a space here holds the number `number`.
pub fn holds_number(db: &Read<'_>, number: SpaceNumber) -> Result<bool> {
    crate::exists(db, "SELECT 1 FROM spaces WHERE number=?1", [number])
}

/// What text for people selects the space `id`: its number while it
/// exists, else its ID, as [`SpaceSelector::shown`] says.
pub fn shown(db: &Read<'_>, id: &SpaceId) -> Result<SpaceSelector> {
    Ok(SpaceSelector::shown(id, number(db, id)?))
}

/// The number of the space `id`, while it exists and has one.
pub fn number(db: &Read<'_>, id: &SpaceId) -> Result<Option<SpaceNumber>> {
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
pub fn find_workspace(db: &Read<'_>, id: &SpaceId) -> Result<Option<Workspace>> {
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

/// The lifecycle state of the workspace `id`, while it exists.
pub fn workspace_state(db: &Read<'_>, id: &SpaceId) -> Result<Option<WorkspaceState>> {
    Ok(db
        .query_row("SELECT state FROM workspaces WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .optional()?)
}

/// The workspaces among those `among` covers, or every workspace without
/// it.
pub fn workspaces_among(db: &Read<'_>, among: Option<&Among>) -> Result<Vec<Workspace>> {
    let sql = format!(
        "SELECT {WORKSPACE_COLUMNS} FROM spaces JOIN workspaces USING(id)
            WHERE ?1 IS NULL OR {}",
        Among::condition("id")
    );
    Ok(db
        .prepare_cached(&sql)?
        .query_map([among], crate::workspace)?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn is_workspace(db: &Read<'_>, id: &SpaceId) -> Result<bool> {
    crate::exists(db, "SELECT 1 FROM workspaces WHERE id=?1", [id])
}

pub fn is_chat(db: &Read<'_>, id: &SpaceId) -> Result<bool> {
    crate::exists(
        db,
        "SELECT 1 FROM spaces WHERE id=?1 AND id NOT IN (SELECT id FROM workspaces)",
        [id],
    )
}

/// The records the rows of the space `id` and its workspace hold: none
/// for a row that is gone. Until the writers put the records themselves,
/// each write of the rows puts what this reads.
pub fn row_records(
    db: &Connection,
    id: &SpaceId,
) -> Result<(
    Option<crate::space_records::SpaceRow>,
    Option<crate::workspace_records::WorkspaceRow>,
)> {
    let space = db
        .query_row(
            "SELECT repository_id,number,narrowing,root_dir,disposable,task,record
                FROM spaces WHERE id=?1",
            [id],
            |row| {
                let narrowing: Option<Json<crate::narrowings::NarrowingRecord>> = row.get(2)?;
                Ok(crate::space_records::SpaceRow {
                    id: id.clone(),
                    repository_id: row.get(0)?,
                    number: row.get(1)?,
                    narrowing: narrowing.map(Json::into_inner).unwrap_or_default(),
                    root_dir: row.get::<_, Option<String>>(3)?.map(PathBuf::from),
                    disposable: row.get(4)?,
                    task: row.get(5)?,
                    record: crate::space_records::stored(row, "record")?,
                })
            },
        )
        .optional()?;
    let workspace = db
        .query_row(
            "SELECT path,worktree_number,state,branch,start_commit,made_for,base_commit,
                base_ref,git_dir,base_workspace_id,pending_plan,setup_finished,
                setup_skipped,builds_on,record
                FROM workspaces WHERE id=?1",
            [id],
            |row| {
                let stored: Json<crate::workspace_records::WorkspaceRecord> = row.get("record")?;
                Ok(crate::workspace_records::WorkspaceRow {
                    id: id.clone(),
                    path: PathBuf::from(row.get::<_, String>("path")?),
                    worktree_number: row.get("worktree_number")?,
                    state: row.get("state")?,
                    head: crate::rows::head(row)?.into(),
                    checkout: crate::rows::checkout(row)?.into(),
                    base_workspace_id: row.get("base_workspace_id")?,
                    setup_finished: row.get("setup_finished")?,
                    setup_skipped: row.get("setup_skipped")?,
                    builds_on: row.get("builds_on")?,
                    record: stored.into_inner(),
                })
            },
        )
        .optional()?;
    Ok((space, workspace))
}

#[cfg(test)]
mod tests;
