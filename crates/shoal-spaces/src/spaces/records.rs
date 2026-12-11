//! The row each space has in `spaces`, which a `workspaces` row extends for
//! a space with a worktree. That row goes in first, in the same
//! transaction, so that the journal's record of the creation reads both.
use std::path::Path;

use anyhow::Result;

use crate::daemon::{NumberRecords, Records};
use rusqlite::params;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::space_names::SpaceName;
use shoal_store::records::Json;
use shoal_store::space_records::{SpaceRecord, SpaceWriter, StoredSpace};
use shoal_store::workspace_records::WorkspaceWriter;
use shoal_store::{Key, State, Write};

use crate::{
    config::{modes::ModeName, permissions::PermissionsConfig},
    restore, store, threads,
};

pub struct NewSpace<'a> {
    pub id: &'a SpaceId,
    pub repository_id: Option<&'a RepositoryId>,
    pub name: &'a SpaceName,
    /// The number it keeps, as a restored space does. 0 takes the next one
    /// of the hub's sequence on a machine of a hub, and else the smallest
    /// one free here.
    pub number: SpaceNumber,
    pub mode: Option<&'a ModeName>,
    pub narrowing: &'a PermissionsConfig,
    /// A conversion keeps it.
    pub created_at: crate::time::UnixTime,
    /// The `root_dir` a space without a repository started in.
    pub root_dir: Option<&'a Path>,
    pub disposable: bool,
    /// Whether lists leave it out, as they do a task's space.
    pub hidden: bool,
}

/// The `workspaces` row of a space with a worktree is already recorded.
/// Returns its number.
pub fn record(tx: &Write<'_>, records: &dyn Records, space: &NewSpace<'_>) -> Result<SpaceNumber> {
    ensure_worktree_has_repository(tx, space.id, space.repository_id)?;
    let number = new_number(tx, records.numbers(), space)?;
    insert(tx, space, number)?;
    shoal_store::journal::created(tx, space.id)?;
    // A restored space's threads outlived its record.
    threads::number_space(tx, space.id, number)?;
    Ok(number)
}

/// The number `space` takes: the one it keeps, else the hub's next, else
/// the smallest one free here.
fn new_number(
    tx: &Write<'_>,
    numbers: &dyn NumberRecords,
    space: &NewSpace<'_>,
) -> Result<SpaceNumber> {
    if space.number.get() != 0 {
        return Ok(space.number);
    }
    match numbers.next_space_number(tx, space.id)? {
        Some(number) => Ok(number),
        None => shoal_store::spaces::free_number(&tx.read()),
    }
}

/// Inserts the row of `space` under `number`.
fn insert(tx: &Write<'_>, space: &NewSpace<'_>, number: SpaceNumber) -> Result<()> {
    let record = StoredSpace {
        name: space.name.clone(),
        mode: space.mode.cloned(),
        created_at: space.created_at,
        hidden: space.hidden,
    };
    tx.execute(
        "INSERT INTO spaces(id,repository_id,record,number,narrowing,root_dir,disposable)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![
            space.id,
            space.repository_id,
            Json::<SpaceRecord>::new(record),
            number,
            store::narrowing_column(space.narrowing),
            space
                .root_dir
                .map(|root| root.to_string_lossy().into_owned()),
            space.disposable,
        ],
    )?;
    put_records(tx, space.id)
}

/// The space takes or loses its worktree, starting in `mode` there. Runs
/// once its `workspaces` row is recorded or gone, which the journal reads.
pub fn convert(
    tx: &Write<'_>,
    id: &SpaceId,
    root_dir: Option<&Path>,
    mode: &ModeName,
    narrowing: &PermissionsConfig,
) -> Result<()> {
    let repository = shoal_store::spaces::repository_of(&tx.state(), id);
    ensure_worktree_has_repository(tx, id, repository.as_ref())?;
    super::record::update(tx, id, |stored| stored.mode = Some(mode.clone()))?;
    tx.execute(
        "UPDATE spaces SET narrowing=?2,root_dir=?3 WHERE id=?1",
        params![
            id,
            store::narrowing_column(narrowing),
            root_dir.map(|root| root.to_string_lossy().into_owned()),
        ],
    )?;
    put_records(tx, id)?;
    tx.query_row(
        "SELECT journal_append('converted', ?1, json_object())",
        [id],
        |_| Ok(()),
    )?;
    Ok(())
}

/// The space `id` runs its agents in `mode`, narrowed by `narrowing`.
pub fn record_mode(
    tx: &Write<'_>,
    id: &SpaceId,
    mode: &ModeName,
    narrowing: &PermissionsConfig,
) -> Result<()> {
    super::record::update(tx, id, |stored| stored.mode = Some(mode.clone()))?;
    tx.execute(
        "UPDATE spaces SET narrowing=?2 WHERE id=?1",
        params![id, store::narrowing_column(narrowing)],
    )?;
    put_records(tx, id)
}

/// Give the space `id` the mode `mode`, or none, leaving its narrowing.
#[cfg(any(test, feature = "test-support"))]
pub fn set_mode(tx: &Write<'_>, id: &SpaceId, mode: Option<ModeName>) -> Result<()> {
    super::record::update(tx, id, |stored| stored.mode = mode)?;
    Ok(())
}

/// Record that the space `id` was created `at`.
#[cfg(any(test, feature = "test-support"))]
pub fn set_created_at(tx: &Write<'_>, id: &SpaceId, at: crate::time::UnixTime) -> Result<()> {
    super::record::update(tx, id, |stored| stored.created_at = at)?;
    Ok(())
}

/// The space `id` takes the number `to`, which its threads follow.
pub fn renumber(tx: &Write<'_>, id: &SpaceId, to: SpaceNumber) -> Result<()> {
    set_number(tx, id, to)?;
    threads::number_space(tx, id, to)
}

fn set_number(tx: &Write<'_>, id: &SpaceId, to: SpaceNumber) -> Result<()> {
    tx.execute("UPDATE spaces SET number=?2 WHERE id=?1", params![id, to])?;
    put_records(tx, id)
}

/// Refuses a worktree for a space without a repository, which has none to
/// check out.
fn ensure_worktree_has_repository(
    tx: &Write<'_>,
    id: &SpaceId,
    repository: Option<&RepositoryId>,
) -> Result<()> {
    if repository.is_none() && store::spaces::is_workspace(&tx.state(), id) {
        let space = store::spaces::shown(&tx.state(), id);
        anyhow::bail!("space {space} has no repository, so it has no worktree");
    }
    Ok(())
}

/// Removes its kind's row and what the tables of spaces hold for it too,
/// linking the spaces a move left below it to it again.
/// Its threads, changes and handoffs stay while it has a removal record,
/// though its threads lose its number. Returns whether it was recorded.
pub fn remove(tx: &Write<'_>, id: &SpaceId) -> Result<bool> {
    // Read first: the spaces a move or takeover left below it link to it
    // again once it ends here.
    let left = crate::spaces::export::staying::left_below(&tx.state(), id);
    let leaving = crate::tree::Parent::leaving(tx, id)?;
    if !delete(tx, id)? {
        return Ok(false);
    }
    crate::tree::unlink_children(tx, id)?;
    for space in &left {
        crate::tree::set_parent(tx, space, Some(&leaving))?;
        crate::spaces::export::staying::moved::forget(tx, space);
    }
    threads::number_space(tx, id, SpaceNumber::default())?;
    if !restore::records::kept(tx, id)? {
        restore::records::forget_kept(tx, id)?;
    }
    Ok(true)
}

/// Deletes the row of the space `id`, which its rows in other tables
/// follow, and has the workspaces built on it build on its base. Returns
/// whether it had one.
fn delete(tx: &Write<'_>, id: &SpaceId) -> Result<bool> {
    crate::workspace::stack::pass_on_base(tx, id)?;
    shoal_store::journal::leaving(tx, id)?;
    let deleted = tx.execute("DELETE FROM spaces WHERE id=?1", [id])? == 1;
    put_records(tx, id)?;
    Ok(deleted)
}

/// The ref the base of the workspace `id` came from, while it records one.
pub(crate) fn base_ref(tx: &Write<'_>, id: &SpaceId) -> Option<String> {
    let state = tx.state();
    let workspace = shoal_store::spaces::workspace_row(&state, id)?;
    workspace.base()?.reference.clone()
}

/// Give the journaled creation of the workspace `id` the ref its base came
/// from, once it records one where it recorded none, `before`.
pub(crate) fn journal_base_ref(tx: &Write<'_>, id: &SpaceId, before: Option<String>) -> Result<()> {
    match (before, base_ref(tx, id)) {
        (None, Some(reference)) => shoal_store::journal::amend_created_base(tx, id, &reference),
        _ => Ok(()),
    }
}

/// Put the records of the space `id` and its workspace as their rows now
/// hold them, and remove those whose rows went. Each write of the rows
/// does so until the records alone keep the spaces.
pub(crate) fn put_records(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    let (space, workspace) = shoal_store::spaces::row_records(tx, id)?;
    let key = Key::new(id.as_str());
    match space {
        Some(space) => tx.put(&SpaceWriter::new(), space),
        None => _ = tx.remove(&SpaceWriter::new(), &key),
    }
    match workspace {
        Some(workspace) => tx.put(&WorkspaceWriter::new(), workspace),
        None => _ = tx.remove(&WorkspaceWriter::new(), &key),
    }
    Ok(())
}

/// Whether the space `id` has its record here.
pub fn exists(state: &State, id: &SpaceId) -> bool {
    shoal_store::spaces::exists(state, id)
}

#[cfg(test)]
mod tests;
