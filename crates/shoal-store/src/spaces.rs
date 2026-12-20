//! The reads of a space's own row and its workspace's that the subsystems
//! share.
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::Result;
use shoal_ids::{
    repository_ids::RepositoryId,
    space_ids::{SpaceId, SpaceNumber},
    worktree_ids::{WorktreeId, WorktreeNumber},
};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_protocol::time::UnixTime;
use shoal_protocol::{model::Workspace, state::WorkspaceState};

use crate::space_records::{BY_NUMBER, BY_REPOSITORY, BY_WORKTREE, SpaceKind, SpaceRow};
use crate::workspace_records::{BY_BASE, BY_PATH, WorkspaceKind, WorkspaceRow};
use crate::{Key, State};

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

/// The record of the worktree the agent of the space `id` works in, while
/// both exist.
pub fn workspace_row<'a>(state: &'a State, id: &SpaceId) -> Option<&'a WorkspaceRow> {
    worktree_row(state, space(state, id)?.worktree.as_ref()?)
}

/// The record of the worktree `id`, while it exists.
pub fn worktree_row<'a>(state: &'a State, id: &WorktreeId) -> Option<&'a WorkspaceRow> {
    state.get::<WorkspaceKind>(&Key::new(id.as_str()))
}

/// The spaces whose agents work in the worktree `id`.
pub fn working_in<'a>(state: &'a State, id: &WorktreeId) -> impl Iterator<Item = &'a SpaceRow> {
    state.find::<SpaceKind>(&BY_WORKTREE, &Key::new(id.as_str()))
}

/// The space whose agent works in the worktree `workspace`, first by its
/// creation, while one does.
pub fn worker<'a>(state: &'a State, workspace: &WorkspaceRow) -> Option<&'a SpaceRow> {
    working_in(state, &workspace.id).min_by_key(|space| (space.record.created_at, space.number))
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

/// The workspace working in the worktree the worktree of the workspace
/// `id` builds on, while it builds on one.
pub fn base_workspace(state: &State, id: &SpaceId) -> Option<SpaceId> {
    let base = workspace_row(state, id)?.base_worktree_id.as_ref()?;
    Some(worker(state, worktree_row(state, base)?)?.id.clone())
}

/// Whether the worktree of the workspace `workspace` is that of `on` or
/// builds on it, through each base in turn. A line of bases that leads back
/// into itself ends the walk.
pub fn builds_on(state: &State, workspace: &SpaceId, on: &SpaceId) -> bool {
    let (Some(start), Some(on)) = (worktree_of(state, workspace), worktree_of(state, on)) else {
        return false;
    };
    let mut line = vec![start];
    while line.last() != Some(&on) {
        let at = line
            .last()
            .expect("the line starts at the workspace's worktree");
        let base = worktree_row(state, at).and_then(|row| row.base_worktree_id.clone());
        match base {
            Some(next) if !line.contains(&next) => line.push(next),
            _ => return false,
        }
    }
    true
}

/// Each workspace whose worktree builds on another, with the workspace
/// working in that base worktree.
pub fn bases(state: &State) -> Vec<(SpaceId, SpaceId)> {
    (state.all::<WorkspaceKind>())
        .filter_map(|workspace| {
            let base = worktree_row(state, workspace.base_worktree_id.as_ref()?)?;
            let base = worker(state, base)?.id.clone();
            Some((worker(state, workspace)?.id.clone(), base))
        })
        .collect()
}

/// The worktree the agent of the space `id` works in, while it has one.
pub fn worktree_of(state: &State, id: &SpaceId) -> Option<WorktreeId> {
    space(state, id)?.worktree.clone()
}

/// Every worktree of the repository `repository`, whether a space works in
/// it or only holds it.
pub fn worktree_ids_of(state: &State, repository: &RepositoryId) -> Vec<WorktreeId> {
    (state.all::<WorkspaceKind>())
        .filter(|worktree| &worktree.repository_id == repository)
        .map(|worktree| worktree.id.clone())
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

/// The worktrees that build on the worktree `base`.
pub fn stacked_on<'a>(state: &'a State, base: &WorktreeId) -> Vec<&'a WorkspaceRow> {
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
pub fn free_number(state: &State) -> SpaceNumber {
    let held = crate::number_holds::held(state).chain(numbers_held(state));
    SpaceNumber::smallest_free(held)
}

/// The smallest number that no worktree here holds, nor one of `held`.
pub fn free_worktree_number(
    state: &State,
    held: impl IntoIterator<Item = WorktreeNumber>,
) -> WorktreeNumber {
    let worktrees = (state.all::<WorkspaceKind>()).map(|workspace| workspace.worktree_number);
    WorktreeNumber::smallest_free(worktrees.chain(held))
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

/// The worktree `worktree` as the space `id` acts in it, while both exist,
/// whether or not its agent works there.
pub fn find_workspace_in(
    state: &State,
    id: &SpaceId,
    worktree: &WorktreeId,
) -> Result<Option<Workspace>> {
    let (Some(space), Some(workspace)) = (space(state, id), worktree_row(state, worktree)) else {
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
        .filter_map(|workspace| Some((worker(state, workspace)?, workspace)))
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

#[cfg(test)]
mod tests;
