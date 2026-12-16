//! The record each space has of core's `spaces` kind, which a `workspaces`
//! record extends for a space with a worktree. That record goes in first,
//! in the same transaction, so that the journal's record of the creation
//! reads both.
use std::path::Path;

use anyhow::Result;

use crate::daemon::{NumberRecords, Records};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::events::SpaceEvent;
use shoal_protocol::space_names::SpaceName;
use shoal_store::journal::retention::{self, Deletion};
use shoal_store::narrowings::narrowing_keys;
use shoal_store::space_records::{SpaceRow, SpaceWriter, StoredSpace};
use shoal_store::workspace_records::{WorkspaceRow, WorkspaceWriter};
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
    /// The worktree its agent works in, which the space's creation names.
    pub worktree: Option<&'a WorktreeId>,
    pub disposable: bool,
    /// Whether lists leave it out, as they do a task's space.
    pub hidden: bool,
}

/// The `workspaces` record of a space with a worktree is already put.
/// A restored space takes its removal record, so no interruption of the
/// restore leaves the record for its next removal to expose, and keeps
/// whether an agent started in it. Returns its number.
pub fn record(tx: &Write<'_>, records: &dyn Records, space: &NewSpace<'_>) -> Result<SpaceNumber> {
    ensure_worktree_has_repository(tx, space.id, space.repository_id)?;
    let number = new_number(tx, records.numbers(), space)?;
    let removed = restore::records::take(tx, space.id);
    let agent_started = removed.is_some_and(|removed| removed.agent_started);
    insert(tx, space, number, agent_started)?;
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
        None => Ok(shoal_store::spaces::free_number(&tx.state())),
    }
}

/// Puts the record of `space` under `number`.
fn insert(
    tx: &Write<'_>,
    space: &NewSpace<'_>,
    number: SpaceNumber,
    agent_started: bool,
) -> Result<()> {
    let record = StoredSpace {
        name: space.name.clone(),
        mode: space.mode.cloned(),
        created_at: space.created_at,
        hidden: space.hidden,
        agent_started,
    };
    let row = SpaceRow {
        id: space.id.clone(),
        repository_id: space.repository_id.cloned(),
        number: Some(number),
        narrowing: narrowing_keys(space.narrowing),
        root_dir: space.root_dir.map(Path::to_path_buf),
        worktree: space.worktree.cloned(),
        disposable: space.disposable,
        task: None,
        record,
    };
    tx.put(&SpaceWriter::new(), row);
    Ok(())
}

/// The space takes or loses its worktree, starting in `mode` there. Runs
/// once its `workspaces` record is put or gone, which the journal reads.
pub fn convert(
    tx: &Write<'_>,
    id: &SpaceId,
    root_dir: Option<&Path>,
    mode: &ModeName,
    narrowing: &PermissionsConfig,
) -> Result<()> {
    let repository = shoal_store::spaces::repository_of(&tx.state(), id);
    ensure_worktree_has_repository(tx, id, repository.as_ref())?;
    update_space(tx, id, |row| {
        row.record.mode = Some(mode.clone());
        row.narrowing = narrowing_keys(narrowing);
        row.root_dir = root_dir.map(Path::to_path_buf);
    });
    shoal_store::journal::append(tx, id, SpaceEvent::Converted { handoff: None })
}

/// The space `id` runs its agents in `mode`, narrowed by `narrowing`.
pub fn record_mode(
    tx: &Write<'_>,
    id: &SpaceId,
    mode: &ModeName,
    narrowing: &PermissionsConfig,
) -> Result<()> {
    update_space(tx, id, |row| {
        row.record.mode = Some(mode.clone());
        row.narrowing = narrowing_keys(narrowing);
    });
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
    update_space(tx, id, |row| row.number = Some(to));
    Ok(())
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

/// Removes its record and what the records and tables of spaces hold for it,
/// linking the spaces a move left below it to it again.
/// Its threads, changes and handoffs stay while it has a removal record,
/// though its threads lose its number. Returns whether it was recorded.
pub fn remove(tx: &Write<'_>, id: &SpaceId) -> Result<bool> {
    remove_taking(tx, id, std::slice::from_ref(id))
}

/// [`remove`] by the removal that takes `taken`.
pub fn remove_taking(tx: &Write<'_>, id: &SpaceId, taken: &[SpaceId]) -> Result<bool> {
    // Read first: the spaces a move or takeover left below it link to it
    // again once it ends here.
    let left = crate::spaces::export::staying::left_below(&tx.state(), id);
    let leaving = crate::tree::Parent::leaving(tx, id)?;
    if !delete(tx, id, taken)? {
        return Ok(false);
    }
    crate::tree::move_children_to_root(tx, id)?;
    for space in &left {
        crate::tree::set_parent(tx, space, &leaving)?;
        crate::spaces::export::staying::moved::forget(tx, space);
    }
    threads::number_space(tx, id, SpaceNumber::default())?;
    if !shoal_store::removed_spaces::is_removed(&tx.state(), id) {
        restore::records::forget_kept(tx, id)?;
    }
    Ok(true)
}

/// Removes the record of the space `id`, which the records and rows that
/// name it follow. Returns whether it had one.
fn delete(tx: &Write<'_>, id: &SpaceId, taken: &[SpaceId]) -> Result<bool> {
    shoal_store::journal::leaving(tx, id)?;
    let reached = crate::accesses::records::reached_by(&tx.state(), id);
    leave_worktrees(tx, id, taken, &reached)?;
    let repository_id = shoal_store::spaces::repository_of(&tx.state(), id);
    if !tx.remove(&SpaceWriter::new(), &Key::new(id.as_str())) {
        return Ok(false);
    }
    retention::record(
        tx,
        Deletion {
            space_id: id.clone(),
            repository_id,
            removed_at: crate::time::UnixTime::now(),
        },
    );
    Ok(true)
}

/// The space `id` leaves each worktree of `reached` as the removal that
/// takes `taken` ends it here: the worktrees its removal record takes go,
/// and those built on one then build on its base; it loses its access to
/// the others. Refused when the removal would leave a worktree behind, as
/// [`crate::accesses::records::leave`] says.
pub(crate) fn leave_worktrees(
    tx: &Write<'_>,
    id: &SpaceId,
    taken: &[SpaceId],
    reached: &[WorktreeId],
) -> Result<()> {
    for worktree in crate::accesses::records::leave(tx, id, taken, reached)? {
        crate::workspace::stack::pass_on_base(tx, &worktree)?;
        tx.remove(&WorkspaceWriter::new(), &Key::new(worktree.as_str()));
    }
    Ok(())
}

/// The worktree `worktree`, held for its removal for every space, goes with
/// every access to it. Refuses one that is not held, as when a restore
/// readied it meanwhile, or that a space works in.
pub(crate) fn remove_worktree(tx: &Write<'_>, worktree: &WorktreeId) -> Result<()> {
    let state = tx.state();
    let removing = shoal_store::spaces::worktree_row(&state, worktree)
        .is_some_and(|row| row.state == crate::state::WorkspaceState::Removing);
    anyhow::ensure!(removing, "worktree {worktree} is no longer being removed");
    let worker = shoal_store::spaces::working_in(&state, worktree).next();
    if let Some(worker) = worker {
        anyhow::bail!(
            "{} started working in worktree {worktree} meanwhile",
            shoal_store::spaces::shown(&state, &worker.id)
        );
    }
    crate::workspace::stack::pass_on_base(tx, worktree)?;
    tx.remove(&WorkspaceWriter::new(), &Key::new(worktree.as_str()));
    Ok(())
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

/// The agent of the space `id` works in `worktree` from now on, or in its
/// repository's checkout or `root_dir` without one.
pub fn work_in(tx: &Write<'_>, id: &SpaceId, worktree: Option<&WorktreeId>) {
    update_space(tx, id, |row| row.worktree = worktree.cloned());
}

/// Change the record of the space `id` as `change` does. Returns whether
/// it has one.
pub(crate) fn update_space(
    tx: &Write<'_>,
    id: &SpaceId,
    change: impl FnOnce(&mut SpaceRow),
) -> bool {
    let Some(mut row) = shoal_store::spaces::space(&tx.state(), id).cloned() else {
        return false;
    };
    change(&mut row);
    tx.put(&SpaceWriter::new(), row);
    true
}

/// Change the record of the workspace `id` as `change` does. Returns
/// whether it has one.
pub(crate) fn update_workspace(
    tx: &Write<'_>,
    id: &SpaceId,
    change: impl FnOnce(&mut WorkspaceRow),
) -> bool {
    let Some(worktree) = shoal_store::spaces::worktree_of(&tx.state(), id) else {
        return false;
    };
    update_worktree(tx, &worktree, change)
}

/// Change the record of the worktree `id` as `change` does. Returns
/// whether it has one.
pub(crate) fn update_worktree(
    tx: &Write<'_>,
    id: &WorktreeId,
    change: impl FnOnce(&mut WorkspaceRow),
) -> bool {
    let Some(mut row) = shoal_store::spaces::worktree_row(&tx.state(), id).cloned() else {
        return false;
    };
    change(&mut row);
    tx.put(&WorkspaceWriter::new(), row);
    true
}

/// Whether the space `id` has its record here.
pub fn exists(state: &State, id: &SpaceId) -> bool {
    shoal_store::spaces::exists(state, id)
}

#[cfg(test)]
mod tests;
