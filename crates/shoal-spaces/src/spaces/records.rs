//! The row each space has in `spaces`, which a `workspaces` row extends for
//! a space with a worktree. That row goes in first, in the same
//! transaction, so that what journals the space's creation reads both.
use std::path::Path;

use anyhow::Result;

use crate::daemon::Records;
use rusqlite::{Connection, params};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::space_names::SpaceName;
use shoal_store::Write;
use shoal_store::records::Json;
use shoal_store::space_records::{SpaceRecord, StoredSpace};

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
    /// Where a space without a worktree runs: the workspace whose worktree
    /// it runs in, or the `root_dir` a space without a repository started
    /// in.
    pub within: Option<&'a SpaceId>,
    pub root_dir: Option<&'a Path>,
    pub disposable: bool,
    /// Whether lists leave it out, as they do a task's space.
    pub hidden: bool,
}

/// The `workspaces` row of a space with a worktree is already recorded.
/// Returns its number.
pub fn record(tx: &Write<'_>, records: &dyn Records, space: &NewSpace<'_>) -> Result<SpaceNumber> {
    ensure_worktree_has_repository(tx, space.id, space.repository_id)?;
    // A space recorded with 0 takes the smallest number free.
    let number = match space.number.get() {
        0 => records
            .numbers()
            .next_space_number(tx, space.id)?
            .unwrap_or_default(),
        _ => space.number,
    };
    let number = insert(tx, space, number)?;
    below_root(tx, space.id)?;
    // A restored space's threads outlived its record.
    threads::number_space(tx, space.id, number)?;
    Ok(number)
}

/// Inserts the row of `space` under `number`, 0 for the smallest one free.
/// Returns the number it took.
fn insert(tx: &Write<'_>, space: &NewSpace<'_>, number: SpaceNumber) -> Result<SpaceNumber> {
    let record = StoredSpace {
        name: space.name.clone(),
        mode: space.mode.cloned(),
        created_at: space.created_at,
        hidden: space.hidden,
    };
    Ok(tx.query_row(
        "INSERT INTO spaces(id,repository_id,record,number,narrowing,within_id,root_dir,
            disposable)
         VALUES (?1,?2,?3,COALESCE(NULLIF(?4,0),(SELECT number FROM free_space_number)),
            ?5,?6,?7,?8)
         RETURNING number",
        params![
            space.id,
            space.repository_id,
            Json::<SpaceRecord>::new(record),
            number,
            store::narrowing_column(space.narrowing),
            space.within,
            space
                .root_dir
                .map(|root| root.to_string_lossy().into_owned()),
            space.disposable,
        ],
        |row| row.get(0),
    )?)
}

/// Every space has a parent: until one is recorded, space 0, which stands
/// for the user. A creation may record the parent first.
fn below_root(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    let record = shoal_store::parent_records::StoredParent::default();
    tx.execute(
        "INSERT OR IGNORE INTO space_parents(space_id,parent_id,record) VALUES (?1,?2,?3)",
        params![
            id,
            SpaceId::root(),
            Json::<shoal_store::parent_records::ParentRecord>::new(record)
        ],
    )?;
    Ok(())
}

/// The space takes or loses its worktree, starting in `mode` there. Runs
/// once its `workspaces` row is recorded or gone, which the journal reads.
pub fn convert(
    tx: &Write<'_>,
    id: &SpaceId,
    (within, root_dir): (Option<&SpaceId>, Option<&Path>),
    mode: &ModeName,
    narrowing: &PermissionsConfig,
) -> Result<()> {
    let repository: Option<RepositoryId> = tx.query_row(
        "SELECT repository_id FROM spaces WHERE id=?1",
        [id],
        |row| row.get(0),
    )?;
    ensure_worktree_has_repository(tx, id, repository.as_ref())?;
    super::record::update(tx, id, |stored| stored.mode = Some(mode.clone()))?;
    tx.execute(
        "UPDATE spaces SET narrowing=?2,within_id=?3,root_dir=?4 WHERE id=?1",
        params![
            id,
            store::narrowing_column(narrowing),
            within,
            root_dir.map(|root| root.to_string_lossy().into_owned()),
        ],
    )?;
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
    Ok(())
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
    Ok(())
}

/// Refuses a worktree for a space without a repository, which has none to
/// check out.
fn ensure_worktree_has_repository(
    tx: &Write<'_>,
    id: &SpaceId,
    repository: Option<&RepositoryId>,
) -> Result<()> {
    if repository.is_none() && store::spaces::is_workspace(tx, id)? {
        let space = store::spaces::shown(tx, id)?;
        anyhow::bail!("space {space} has no repository, so it has no worktree");
    }
    Ok(())
}

/// Removes its kind's row and what the tables of spaces hold for it too,
/// linking the spaces a move left below it to it again.
/// Its threads, changes and handoffs stay while it has a removal record,
/// though its threads lose its number. Returns whether it was recorded.
pub fn remove(tx: &Write<'_>, id: &SpaceId) -> Result<bool> {
    // Read first: the spaces a move or takeover left below it go with its
    // row, and link to it again once it ends here.
    let left = crate::spaces::export::staying::left_below(tx, id)?;
    let leaving = crate::tree::Parent::leaving(tx, id)?;
    if !delete(tx, id)? {
        return Ok(false);
    }
    crate::tree::unlink_children(tx, id)?;
    for space in &left {
        crate::tree::set_parent(tx, space, Some(&leaving))?;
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
    Ok(tx.execute("DELETE FROM spaces WHERE id=?1", [id])? == 1)
}

/// Whether the space `id` has its record here.
pub fn exists(db: &Connection, id: &SpaceId) -> Result<bool> {
    store::exists(db, "SELECT 1 FROM spaces WHERE id=?1", [id])
}

#[cfg(test)]
mod tests;
