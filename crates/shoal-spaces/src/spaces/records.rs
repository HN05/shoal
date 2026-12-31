//! A space's `workspaces` record goes in first, in the same transaction, so
//! that the journal's record of the creation reads both.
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
use shoal_store::space_records::{PreviousDirectory, SpaceRow, SpaceWriter, StoredSpace};
use shoal_store::workspace_records::{WorkspaceRow, WorkspaceWriter};
use shoal_store::{Key, State, Write};

use crate::{
    config::{modes::ModeName, permissions::PermissionsConfig},
    restore, store, threads,
};

pub struct NewSpace<'a> {
    pub labels: &'a shoal_protocol::labels::Labels,
    pub id: &'a SpaceId,
    pub repository_id: Option<&'a RepositoryId>,
    pub name: &'a SpaceName,
    /// 0 takes the next one of the hub's sequence on a machine of a hub, and
    /// else the smallest one free here.
    pub number: SpaceNumber,
    pub mode: Option<&'a ModeName>,
    pub narrowing: &'a PermissionsConfig,
    pub created_at: crate::time::UnixTime,
    pub root_dir: Option<&'a Path>,
    pub worktree: Option<&'a WorktreeId>,
    pub disposable: bool,
    pub hidden: bool,
}

pub(crate) fn record_opened(
    tx: &Write<'_>,
    records: &dyn Records,
    space: &NewSpace<'_>,
) -> Result<(SpaceNumber, crate::follow_ups::FollowUps)> {
    let restored = shoal_store::removed_spaces::is_removed(&tx.state(), space.id);
    let number = record(tx, records, space)?;
    let follow_ups = if restored {
        crate::opened_elsewhere::record_restore(tx, records, space.id)?
    } else {
        Default::default()
    };
    Ok((number, follow_ups))
}

/// The `workspaces` record of a space with a worktree is already put. A
/// restored space takes its removal record, so no interruption of the restore
/// leaves the record for its next removal to expose.
pub fn record(tx: &Write<'_>, records: &dyn Records, space: &NewSpace<'_>) -> Result<SpaceNumber> {
    ensure_worktree_has_repository(tx, space.id, space.repository_id)?;
    let number = new_number(tx, records.numbers(), space)?;
    records.saved_watches().reopen_watches(tx, space.id);
    let removed = restore::records::take(tx, space.id);
    let agent_started = removed.is_some_and(|removed| removed.agent_started);
    insert(tx, space, number, agent_started)?;
    shoal_store::journal::created(tx, space.id)?;
    // A restored space's threads outlived its record.
    threads::number_space(tx, space.id, number)?;
    Ok(number)
}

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

fn insert(
    tx: &Write<'_>,
    space: &NewSpace<'_>,
    number: SpaceNumber,
    agent_started: bool,
) -> Result<()> {
    shoal_protocol::labels::Owner::Space.check(space.labels)?;
    let record = StoredSpace {
        labels: space.labels.clone(),
        name: space.name.clone(),
        mode: space.mode.cloned(),
        created_at: space.created_at,
        hidden: space.hidden,
        agent_started,
        previous_directory: None,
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

/// Runs once its `workspaces` record is put or gone, which the journal reads.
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
    shoal_store::journal::append(
        tx,
        id,
        SpaceEvent::Converted {
            handoff: None,
            mode: None,
        },
    )
}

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

pub fn set_mode(tx: &Write<'_>, id: &SpaceId, mode: Option<ModeName>) -> Result<()> {
    super::record::update(tx, id, |stored| stored.mode = mode)?;
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_created_at(tx: &Write<'_>, id: &SpaceId, at: crate::time::UnixTime) -> Result<()> {
    super::record::update(tx, id, |stored| stored.created_at = at)?;
    Ok(())
}

pub fn renumber(tx: &Write<'_>, id: &SpaceId, to: SpaceNumber) -> Result<()> {
    set_number(tx, id, to)?;
    threads::number_space(tx, id, to)
}

fn set_number(tx: &Write<'_>, id: &SpaceId, to: SpaceNumber) -> Result<()> {
    update_space(tx, id, |row| row.number = Some(to));
    Ok(())
}

fn ensure_worktree_has_repository(
    tx: &Write<'_>,
    id: &SpaceId,
    repository: Option<&RepositoryId>,
) -> Result<()> {
    if repository.is_none() && store::spaces::has_worktree(&tx.state(), id) {
        let space = store::spaces::shown(&tx.state(), id);
        anyhow::bail!("space {space} has no repository, so it has no worktree");
    }
    Ok(())
}

pub fn remove(tx: &Write<'_>, id: &SpaceId) -> Result<bool> {
    remove_taking(tx, id, std::slice::from_ref(id))
}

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

pub(crate) fn base_ref(tx: &Write<'_>, id: &SpaceId) -> Option<String> {
    let state = tx.state();
    let workspace = shoal_store::spaces::workspace_row(&state, id)?;
    workspace.base()?.reference.clone()
}

pub(crate) fn journal_base_ref(tx: &Write<'_>, id: &SpaceId, before: Option<String>) -> Result<()> {
    match (before, base_ref(tx, id)) {
        (None, Some(reference)) => shoal_store::journal::amend_created_base(tx, id, &reference),
        _ => Ok(()),
    }
}

pub fn work_in(tx: &Write<'_>, id: &SpaceId, worktree: Option<&WorktreeId>) {
    update_space(tx, id, |row| row.worktree = worktree.cloned());
}

/// [`work_in`] for a directory change, which remembers where the space
/// worked for `shoal cd -`.
pub fn change_directory(tx: &Write<'_>, id: &SpaceId, worktree: Option<&WorktreeId>) {
    update_space(tx, id, |row| {
        let left = match row.worktree.take() {
            Some(left) => PreviousDirectory::Worktree(left),
            None => PreviousDirectory::Checkout,
        };
        row.record.previous_directory = Some(left);
        row.worktree = worktree.cloned();
    });
}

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

pub fn exists(state: &State, id: &SpaceId) -> bool {
    shoal_store::spaces::exists(state, id)
}

#[cfg(test)]
mod tests;
