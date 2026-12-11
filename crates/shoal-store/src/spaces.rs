//! The reads of a space's own row and its workspace's that the subsystems
//! share.
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};
use shoal_ids::{
    repository_ids::RepositoryId,
    space_ids::{SpaceId, SpaceNumber},
    worktree_ids::{WorktreeId, WorktreeNumber},
};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_protocol::time::UnixTime;
use shoal_protocol::{model::Workspace, state::WorkspaceState};

use crate::records::Json;
use crate::space_records::{BY_NUMBER, BY_REPOSITORY, SpaceKind, SpaceRow};
use crate::workspace_records::{BY_BASE, BY_PATH, WorkspaceKind, WorkspaceRow};
use crate::{Key, Read, State};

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

impl SpaceFacts {
    /// The facts of `space`, whose workspace, while it has a worktree, is
    /// `workspace`.
    fn of(space: &SpaceRow, workspace: Option<&WorkspaceRow>) -> Self {
        Self {
            id: space.id.clone(),
            number: space.number.unwrap_or_default(),
            worktree: workspace.is_some(),
            repository: space.repository_id.clone(),
            name: space.record.name.to_string(),
            created_at: space.record.created_at,
            state: workspace.map(|workspace| workspace.state),
            setup_finished: workspace.is_some_and(|workspace| workspace.setup_finished),
        }
    }
}

/// The record of the space `id`, while it exists.
pub fn space<'a>(state: &'a State, id: &SpaceId) -> Option<&'a SpaceRow> {
    state.get::<SpaceKind>(&Key::new(id.as_str()))
}

/// The record of the workspace `id`, while it exists.
pub fn workspace_row<'a>(state: &'a State, id: &SpaceId) -> Option<&'a WorkspaceRow> {
    state.get::<WorkspaceKind>(&Key::new(id.as_str()))
}

/// The facts of `spaces`, in the order of their creation.
fn facts_in_order<'a>(
    state: &State,
    spaces: impl Iterator<Item = &'a SpaceRow>,
) -> Vec<SpaceFacts> {
    let mut facts: Vec<SpaceFacts> = spaces
        .map(|space| SpaceFacts::of(space, workspace_row(state, &space.id)))
        .collect();
    facts.sort_by_key(|facts| (facts.created_at, facts.number));
    facts
}

/// SQL true when the space in `column` is one of the spaces Shoal records
/// itself, which no command takes as a space: [`SpaceId::BUILT_IN`].
pub fn built_in(column: &str) -> String {
    let ids = SpaceId::BUILT_IN.map(|id| format!("'{id}'")).join(",");
    format!("({column} IN ({ids}))")
}

/// The facts of every space but the built-in ones, in the order of their
/// creation.
pub fn all_facts(state: &State) -> Vec<SpaceFacts> {
    let spaces = (state.all::<SpaceKind>()).filter(|space| !space.id.is_built_in());
    facts_in_order(state, spaces)
}

/// The facts of the space `id`, while it exists.
pub fn facts(state: &State, id: &SpaceId) -> Option<SpaceFacts> {
    let space = space(state, id)?;
    Some(SpaceFacts::of(space, workspace_row(state, id)))
}

/// The facts of each space of the repository `repository`, in the order
/// of their creation.
pub fn facts_of_repository(state: &State, repository: &RepositoryId) -> Vec<SpaceFacts> {
    let key = Key::new(repository.as_str());
    facts_in_order(state, state.find::<SpaceKind>(&BY_REPOSITORY, &key))
}

/// The numbers the spaces here hold.
pub fn numbers_held(state: &State) -> HashSet<SpaceNumber> {
    (state.all::<SpaceKind>())
        .filter_map(|space| space.number)
        .collect()
}

/// Whether a workspace's worktree is at `path`.
pub fn has_worktree_at(state: &State, path: &Path) -> bool {
    let key = Key::new(path.to_string_lossy());
    state.find::<WorkspaceKind>(&BY_PATH, &key).next().is_some()
}

/// The workspace the workspace `id` builds on, while it builds on one.
pub fn base_workspace(state: &State, id: &SpaceId) -> Option<SpaceId> {
    workspace_row(state, id)?.base_workspace_id.clone()
}

/// Whether the workspace `workspace` is `on` or builds on it, through each
/// base in turn. A line of bases that leads back into itself ends the walk.
pub fn builds_on(state: &State, workspace: &SpaceId, on: &SpaceId) -> bool {
    let mut line = vec![workspace.clone()];
    while line.last() != Some(on) {
        let at = line.last().expect("the line starts at the workspace");
        match base_workspace(state, at) {
            Some(next) if !line.contains(&next) => line.push(next),
            _ => return false,
        }
    }
    true
}

/// Each workspace that builds on another, with that base workspace.
pub fn bases(state: &State) -> Vec<(SpaceId, SpaceId)> {
    (state.all::<WorkspaceKind>())
        .filter_map(|workspace| Some((workspace.id.clone(), workspace.base_workspace_id.clone()?)))
        .collect()
}

/// The path of each workspace's worktree.
pub fn worktree_paths(state: &State) -> Vec<PathBuf> {
    (state.all::<WorkspaceKind>())
        .map(|workspace| workspace.path.clone())
        .collect()
}

/// Whether this machine has the space `id`.
pub fn exists(state: &State, id: &SpaceId) -> bool {
    space(state, id).is_some()
}

/// Every space this machine has.
pub fn space_rows(state: &State) -> impl Iterator<Item = &SpaceRow> {
    state.all::<SpaceKind>()
}

/// Every workspace this machine has.
pub fn workspace_rows(state: &State) -> impl Iterator<Item = &WorkspaceRow> {
    state.all::<WorkspaceKind>()
}

/// The workspaces of the repository `repository`, in the order of their
/// creation.
pub fn workspace_rows_of<'a>(state: &'a State, repository: &RepositoryId) -> Vec<&'a WorkspaceRow> {
    let key = Key::new(repository.as_str());
    let mut spaces: Vec<&SpaceRow> = state.find::<SpaceKind>(&BY_REPOSITORY, &key).collect();
    spaces.sort_by_key(|space| (space.record.created_at, space.number));
    (spaces.into_iter())
        .filter_map(|space| workspace_row(state, &space.id))
        .collect()
}

/// The workspaces that build on the workspace `base`.
pub fn stacked_on<'a>(state: &'a State, base: &SpaceId) -> Vec<&'a WorkspaceRow> {
    let key = Key::new(base.as_str());
    state.find::<WorkspaceKind>(&BY_BASE, &key).collect()
}

/// Every space this machine has.
pub fn ids(state: &State) -> Vec<SpaceId> {
    (state.all::<SpaceKind>())
        .map(|space| space.id.clone())
        .collect()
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
pub fn named(state: &State, id: &SpaceId) -> Option<Named> {
    let space = space(state, id)?;
    Some(Named {
        number: space.number,
        name: space.record.name.clone(),
        repository: space.repository_id.clone(),
    })
}

/// The repository of the space `id`, while it exists and has one.
pub fn repository_of(state: &State, id: &SpaceId) -> Option<RepositoryId> {
    space(state, id)?.repository_id.clone()
}

/// The space here that holds the number `number`, while one does.
pub fn with_number(state: &State, number: SpaceNumber) -> Option<&SpaceRow> {
    let key = Key::new(number.get().to_string());
    state.find::<SpaceKind>(&BY_NUMBER, &key).next()
}

/// Whether a space here holds the number `number`.
pub fn holds_number(state: &State, number: SpaceNumber) -> bool {
    with_number(state, number).is_some()
}

/// What text for people selects the space `id`: its number while it
/// exists, else its ID, as [`SpaceSelector::shown`] says.
pub fn shown(state: &State, id: &SpaceId) -> SpaceSelector {
    SpaceSelector::shown(id, number(state, id))
}

/// The number of the space `id`, while it exists and has one.
pub fn number(state: &State, id: &SpaceId) -> Option<SpaceNumber> {
    space(state, id)?.number
}

/// The smallest number that no space here holds, nor a request that
/// outlived the space that made it.
pub fn free_number(db: &Read<'_>) -> Result<SpaceNumber> {
    let mut held = db
        .prepare("SELECT number FROM space_number_holds")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    held.extend(numbers_held(db.state()));
    Ok(SpaceNumber::smallest_free(held))
}

/// The smallest number that no worktree here holds.
pub fn free_worktree_number(state: &State) -> WorktreeNumber {
    WorktreeNumber::smallest_free(
        (state.all::<WorkspaceKind>()).map(|workspace| workspace.worktree_number),
    )
}

/// The number of the worktree `id`, while it exists.
pub fn worktree_number(state: &State, id: &WorktreeId) -> Option<WorktreeNumber> {
    let key = Key::new(id.as_str());
    let workspace = state.get::<WorkspaceKind>(&key)?;
    Some(workspace.worktree_number)
}

/// The workspace `id`, while it exists.
pub fn find_workspace(state: &State, id: &SpaceId) -> Result<Option<Workspace>> {
    let (Some(space), Some(workspace)) = (space(state, id), workspace_row(state, id)) else {
        return Ok(None);
    };
    crate::rows::workspace_of(space, workspace).map(Some)
}

/// The lifecycle state of the workspace `id`, while it exists.
pub fn workspace_state(state: &State, id: &SpaceId) -> Option<WorkspaceState> {
    Some(workspace_row(state, id)?.state)
}

/// The workspaces among those `among` covers, or every workspace without
/// it, in the order of their creation.
pub fn workspaces_among(state: &State, among: Option<&[SpaceId]>) -> Result<Vec<Workspace>> {
    let workspaces: Box<dyn Iterator<Item = &WorkspaceRow>> = match among {
        Some(ids) => Box::new(ids.iter().filter_map(|id| workspace_row(state, id))),
        None => Box::new(state.all::<WorkspaceKind>()),
    };
    let mut rows: Vec<_> = (workspaces)
        .filter_map(|workspace| Some((space(state, &workspace.id)?, workspace)))
        .collect();
    rows.sort_by_key(|(space, _)| (space.record.created_at, space.number));
    (rows.into_iter())
        .map(|(space, workspace)| crate::rows::workspace_of(space, workspace))
        .collect()
}

pub fn is_workspace(state: &State, id: &SpaceId) -> bool {
    workspace_row(state, id).is_some()
}

pub fn is_chat(state: &State, id: &SpaceId) -> bool {
    exists(state, id) && !is_workspace(state, id)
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
