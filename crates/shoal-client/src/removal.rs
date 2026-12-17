use anyhow::{Context as _, Result};
use shoal_protocol::removal::{RemovalChecked, RemovalResult, UnsavedWork};

use crate::connection::{Daemon, Prepared, pages, request};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::{
    absorb::{Absorb, Absorbed},
    cleanup::{ManualCleanup, Selection},
    model::{LocatedRemoved, RemovedSpace, RestoredSpace},
    protocol::{MachineMethod, RemovalMethod},
    transfer::Carrying,
};

pub fn check(space: SpaceSelector, include_changes: bool) -> Prepared<RemovalChecked> {
    Prepared::new(RemovalMethod::CheckRemoval {
        space,
        include_changes,
    })
}

/// Remove the workspace or chat `space`, stopping its agent, deleting only
/// the `unsaved` work the caller saw.
pub async fn remove(
    daemon: &impl Daemon,
    space: SpaceSelector,
    unsaved: UnsavedWork,
) -> Result<RemovalResult> {
    let method = RemovalMethod::RemoveSpace {
        space,
        unsaved,
        keep_user_holds: false,
        above: None,
    };
    request(daemon, method).await
}

/// Start removing `space`, returning once nothing but a change made
/// meanwhile or a step that fails can keep it; a later failure reaches
/// the caller's agent, or else the user's notifications.
pub async fn start(daemon: &impl Daemon, space: SpaceSelector, unsaved: UnsavedWork) -> Result<()> {
    request(daemon, RemovalMethod::StartRemoval { space, unsaved }).await
}

/// Absorb the space `absorb` names into the space that takes its work,
/// returning once its work and records moved; its removal goes on in the
/// background.
pub async fn absorb(daemon: &impl Daemon, absorb: Absorb) -> Result<Absorbed> {
    let absorbed: Box<Absorbed> =
        request(daemon, RemovalMethod::AbsorbSpace(Box::new(absorb))).await?;
    Ok(*absorbed)
}

pub async fn clean_up(
    daemon: &impl Daemon,
    dry_run: bool,
    selection: Selection,
) -> Result<ManualCleanup> {
    request(daemon, RemovalMethod::Cleanup { dry_run, selection }).await
}

pub async fn clean_machine(
    daemon: &impl Daemon,
    cleanup: shoal_protocol::cleanup::machine::Request,
) -> Result<ManualCleanup> {
    request(daemon, MachineMethod::CleanMachine(Box::new(cleanup))).await
}

pub async fn removed(daemon: &impl Daemon) -> Result<Vec<RemovedSpace>> {
    pages(daemon, RemovalMethod::RemovedSpaces).await
}

pub async fn removed_space(
    daemon: &impl Daemon,
    space: SpaceSelector,
    parent: Option<SpaceSelector>,
) -> Result<RemovedSpace> {
    let removed: Vec<RemovedSpace> =
        request(daemon, RemovalMethod::RemovedSpace { space, parent }).await?;
    removed.into_iter().next().context("no such removed space")
}

/// The removed `space`, named by ID, with where its record is kept: here,
/// or on the other joined machine that keeps it; refused with the reason
/// when the caller may not restore it.
pub async fn locate_removed(daemon: &impl Daemon, space: SpaceSelector) -> Result<LocatedRemoved> {
    let located: Box<LocatedRemoved> =
        request(daemon, RemovalMethod::LocateRemovedSpace { space }).await?;
    Ok(*located)
}

/// The removal records of the spaces the removal of `space` took that
/// `carrying` carries, whatever the caller may restore of them.
pub async fn taken_records(
    daemon: &impl Daemon,
    space: SpaceSelector,
    carrying: Carrying,
) -> Result<Vec<RemovedSpace>> {
    request(daemon, RemovalMethod::TakenRecords { space, carrying }).await
}

pub async fn restore(
    daemon: &impl Daemon,
    space: SpaceSelector,
    parent: Option<SpaceSelector>,
) -> Result<RestoredSpace> {
    let restored: Box<RestoredSpace> =
        request(daemon, RemovalMethod::RestoreSpace { space, parent }).await?;
    Ok(*restored)
}

/// Delete the session files the restore that opened `space` returned,
/// which the caller has put in place.
pub async fn drop_restored_sessions(daemon: &impl Daemon, space: SpaceSelector) -> Result<()> {
    request(daemon, RemovalMethod::DropRestoredSessions { space }).await
}

/// Remove `worktree` for every space with access to it.
pub fn remove_worktree(
    worktree: shoal_protocol::model::WorktreeSelector,
) -> Prepared<shoal_protocol::removal::WorktreeGoes> {
    Prepared::new(RemovalMethod::RemoveWorktree { worktree })
}

/// Open the worktree removed for every space that `worktree` names again.
pub async fn restore_worktree(
    daemon: &impl Daemon,
    worktree: shoal_protocol::model::WorktreeSelector,
) -> Result<shoal_protocol::model::RestoredWorktree> {
    let restored: Box<shoal_protocol::model::RestoredWorktree> =
        request(daemon, RemovalMethod::RestoreWorktree { worktree }).await?;
    Ok(*restored)
}
