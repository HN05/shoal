use super::outputs;
use crate::{
    daemon::{
        Manager,
        scope::{Caller, Need, Scoped, confine_target},
    },
    protocol::RemovalMethod,
    transfer::MoveDestination,
};
use anyhow::Result;
use shoal_daemon_base::callers::reach::{Question, Reading};
use shoal_protocol::{approvals::OutsideReach, space_names::SpaceSelector};

impl Scoped for RemovalMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        if moves_to_joined_machine(manager, caller, self).await? {
            return Ok(administered(self));
        }
        let need = self.need();
        match self {
            // The check asks for the user's holds too, so a batch refuses
            // before removing any. It removes nothing, so it takes the
            // caller's own space too, as a move of that space checks it.
            RemovalMethod::CheckRemoval { space, .. } => {
                confine_target(manager, caller, space, need).await?;
                manager
                    .coordination
                    .authorize_held_removal(manager, caller, space, false)
                    .await?;
                Ok(None)
            }
            // The removal takes the user's holds where it releases them.
            RemovalMethod::RemoveSpace { space, .. }
            | RemovalMethod::StartRemoval { space, .. } => Ok(Some(space)),
            // Into a space its scope reaches, the user's holds taken where
            // it may release them. Both spaces are refused together, so that
            // the command asks to reach both at once.
            RemovalMethod::AbsorbSpace(absorb) => {
                let into = (manager.coordination)
                    .ensure_selected_reached(
                        manager,
                        caller,
                        absorb.into.as_mut(),
                        Question::Control,
                    )
                    .await;
                let absorbed = confine_target(manager, caller, &mut absorb.space, Need::Below)
                    .await
                    .map(|()| &mut absorb.space);
                OutsideReach::alongside(absorbed, [into]).map(Some)
            }
            // The worktree lies outside every space: the caller reads it
            // and controls each space that holds it.
            RemovalMethod::RemoveWorktree { worktree } => {
                let found = manager.spaces.selected_worktree(worktree)?;
                (manager.coordination)
                    .ensure_removes_worktree(manager, caller, &found.id)
                    .await?;
                Ok(None)
            }
            // The caller controls a space the restore gives access back to.
            // Without one left, the restore refuses itself.
            RemovalMethod::RestoreWorktree { worktree } => {
                let spaces = manager.spaces.restoring_spaces(worktree)?;
                if spaces.is_empty() {
                    return Ok(None);
                }
                let message = format!("removed worktree {worktree} had no space you control");
                (manager.coordination)
                    .ensure_controls_one(manager, caller, &spaces, message)
                    .await?;
                Ok(None)
            }
            // Its answer confines the spaces to those below the caller's.
            RemovalMethod::StopTargets => Ok(None),
            RemovalMethod::StopSpace { space, .. } => Ok(Some(space)),
            // Its own processes too: a scoped caller's shells and their
            // commands descend from its execution, which keeps them.
            RemovalMethod::StopProcesses { space, .. } => Ok(Some(space)),
            RemovalMethod::CheckStop { space } => Ok(Some(space)),
            // Its answer lists only the spaces the caller may restore.
            RemovalMethod::RemovedSpaces => Ok(None),
            // The machine that keeps the record checks that the caller may
            // restore it, as for a record here.
            RemovalMethod::LocateRemovedSpace { .. } => Ok(None),
            RemovalMethod::RemovedSpace { space, parent }
            | RemovalMethod::RestoreSpace { space, parent } => {
                let restore = manager
                    .spaces
                    .ensure_restorable_by(manager, space, caller)
                    .await;
                let place = check_parent(manager, caller, parent.as_mut()).await;
                OutsideReach::together([restore, place])?;
                Ok(None)
            }
            RemovalMethod::TakenRecords { space, .. }
            | RemovalMethod::DeliverRemovedSpace { space, .. }
            | RemovalMethod::SettleRemovedMove { space, .. } => {
                manager
                    .spaces
                    .ensure_restorable_by(manager, space, caller)
                    .await?;
                Ok(None)
            }
            // A removed space's record, which names no space here to
            // confine it to, goes to a caller that may restore it, as the
            // held move that packed it checked.
            RemovalMethod::ReadHeldPackage { space, .. }
                if manager.spaces.space(space).await.is_err() =>
            {
                manager
                    .spaces
                    .ensure_restorable_by(manager, space, caller)
                    .await?;
                (manager.coordination)
                    .administer(manager, caller, &*self, None)
                    .await?;
                Ok(None)
            }
            RemovalMethod::Cleanup { selection, .. } => {
                outputs::authorize_named(manager, caller, &selection.outputs).await?;
                if selection.outputs_only() {
                    Ok(None)
                } else {
                    administer(manager, caller, self).await
                }
            }
            RemovalMethod::DropRestoredSessions { .. }
            | RemovalMethod::ExportRemovedSpace { .. }
            | RemovalMethod::CopySpace { .. }
            | RemovalMethod::ExportMovingSpace { .. }
            | RemovalMethod::EndMovedSpace { .. }
            | RemovalMethod::AbandonMove { .. }
            | RemovalMethod::DeliverMove { .. }
            | RemovalMethod::DeliverCopy { .. }
            | RemovalMethod::SettleMove { .. }
            | RemovalMethod::ReadHeldPackage { .. }
            | RemovalMethod::ReleaseHeldMove { .. }
            | RemovalMethod::ImportPackage(_)
            | RemovalMethod::ReceiveMove { .. } => administer(manager, caller, self).await,
        }
    }

    fn need(&self) -> Need {
        match self {
            RemovalMethod::RemovedSpaces
            | RemovalMethod::RemovedSpace { .. }
            | RemovalMethod::LocateRemovedSpace { .. } => Need::ReadControlled(Reading::Only),
            RemovalMethod::CheckRemoval { .. } | RemovalMethod::CheckStop { .. } => {
                Need::ReadControlled(Reading::Recording)
            }
            RemovalMethod::StopTargets
            | RemovalMethod::StopProcesses { .. }
            | RemovalMethod::Cleanup { .. }
            | RemovalMethod::RestoreSpace { .. }
            | RemovalMethod::DropRestoredSessions { .. }
            | RemovalMethod::ExportRemovedSpace { .. }
            | RemovalMethod::CopySpace { .. }
            | RemovalMethod::ExportMovingSpace { .. }
            | RemovalMethod::EndMovedSpace { .. }
            | RemovalMethod::AbandonMove { .. }
            | RemovalMethod::ImportPackage(_)
            | RemovalMethod::DeliverMove { .. }
            | RemovalMethod::DeliverCopy { .. }
            | RemovalMethod::ReadHeldPackage { .. }
            | RemovalMethod::ReleaseHeldMove { .. }
            | RemovalMethod::SettleMove { .. }
            | RemovalMethod::TakenRecords { .. }
            | RemovalMethod::DeliverRemovedSpace { .. }
            | RemovalMethod::SettleRemovedMove { .. }
            | RemovalMethod::ReceiveMove { .. } => Need::Control,
            RemovalMethod::RemoveWorktree { .. } | RemovalMethod::RestoreWorktree { .. } => {
                Need::Control
            }
            RemovalMethod::StopSpace { .. }
            | RemovalMethod::RemoveSpace { .. }
            | RemovalMethod::StartRemoval { .. }
            | RemovalMethod::AbsorbSpace(_) => Need::Below,
        }
    }
}

async fn check_parent(
    manager: &Manager,
    caller: &Caller,
    parent: Option<&mut SpaceSelector>,
) -> Result<()> {
    if let Some(parent) = parent {
        manager
            .coordination
            .reached_parent(manager, caller, parent)
            .await?;
    }
    Ok(())
}

/// Whether `method` packs, copies, delivers, settles or ends a move to a
/// joined machine, which takes no permission key, only the reach of
/// `caller`'s scope, which the space it acts on must have; ending a space
/// takes the user's holds of it as the caller's `user_holds` permission
/// allows.
async fn moves_to_joined_machine(
    manager: &Manager,
    caller: &Caller,
    method: &mut RemovalMethod,
) -> Result<bool> {
    match method {
        RemovalMethod::ExportMovingSpace { destination, .. } => {
            Ok(matches!(destination, MoveDestination::Machine(_)))
        }
        // A copy for a joined machine goes among the packages delivered
        // from here, as a move there does.
        RemovalMethod::CopySpace { space, file, .. } => {
            manager
                .spaces
                .copies_for_joined_machine(caller, space, file)
                .await
        }
        RemovalMethod::DeliverCopy { space, .. } => {
            manager.spaces.copies_other_than_own(caller, space).await
        }
        RemovalMethod::EndMovedSpace { space, .. } => {
            let joined = manager.spaces.moves_to_joined_machine(space).await?;
            if joined {
                manager
                    .coordination
                    .authorize_held_removal(manager, caller, space, true)
                    .await?;
            }
            Ok(joined)
        }
        RemovalMethod::AbandonMove { space, .. }
        | RemovalMethod::DeliverMove { space, .. }
        | RemovalMethod::SettleMove { space, .. } => {
            manager.spaces.moves_to_joined_machine(space).await
        }
        RemovalMethod::StopTargets
        | RemovalMethod::StopSpace { .. }
        | RemovalMethod::CheckStop { .. }
        | RemovalMethod::StopProcesses { .. }
        | RemovalMethod::CheckRemoval { .. }
        | RemovalMethod::RemoveSpace { .. }
        | RemovalMethod::StartRemoval { .. }
        | RemovalMethod::AbsorbSpace(_)
        | RemovalMethod::RemoveWorktree { .. }
        | RemovalMethod::RestoreWorktree { .. }
        | RemovalMethod::Cleanup { .. }
        | RemovalMethod::RemovedSpaces
        | RemovalMethod::RemovedSpace { .. }
        | RemovalMethod::LocateRemovedSpace { .. }
        | RemovalMethod::RestoreSpace { .. }
        | RemovalMethod::DropRestoredSessions { .. }
        | RemovalMethod::ExportRemovedSpace { .. }
        | RemovalMethod::ImportPackage(_)
        | RemovalMethod::ReadHeldPackage { .. }
        | RemovalMethod::ReleaseHeldMove { .. }
        | RemovalMethod::TakenRecords { .. }
        | RemovalMethod::DeliverRemovedSpace { .. }
        | RemovalMethod::SettleRemovedMove { .. }
        | RemovalMethod::ReceiveMove { .. } => Ok(false),
    }
}

/// Let `caller` send `method`, which the `admin` permission governs, in its
/// own repository where it imports into one, returning the existing space it
/// acts on, which its scope must reach before it asks approval.
async fn administer<'a>(
    manager: &Manager,
    caller: &Caller,
    method: &'a mut RemovalMethod,
) -> Result<Option<&'a mut SpaceSelector>> {
    let importing = match method {
        RemovalMethod::ImportPackage(import) => {
            check_parent(manager, caller, import.parent.as_mut()).await?;
            import.repository.as_mut()
        }
        RemovalMethod::StopTargets
        | RemovalMethod::StopSpace { .. }
        | RemovalMethod::CheckStop { .. }
        | RemovalMethod::StopProcesses { .. }
        | RemovalMethod::CheckRemoval { .. }
        | RemovalMethod::RemoveSpace { .. }
        | RemovalMethod::StartRemoval { .. }
        | RemovalMethod::AbsorbSpace(_)
        | RemovalMethod::RemoveWorktree { .. }
        | RemovalMethod::RestoreWorktree { .. }
        | RemovalMethod::Cleanup { .. }
        | RemovalMethod::RemovedSpaces
        | RemovalMethod::RemovedSpace { .. }
        | RemovalMethod::LocateRemovedSpace { .. }
        | RemovalMethod::RestoreSpace { .. }
        | RemovalMethod::DropRestoredSessions { .. }
        | RemovalMethod::ExportRemovedSpace { .. }
        | RemovalMethod::CopySpace { .. }
        | RemovalMethod::ExportMovingSpace { .. }
        | RemovalMethod::EndMovedSpace { .. }
        | RemovalMethod::AbandonMove { .. }
        | RemovalMethod::DeliverMove { .. }
        | RemovalMethod::DeliverCopy { .. }
        | RemovalMethod::ReadHeldPackage { .. }
        | RemovalMethod::ReleaseHeldMove { .. }
        | RemovalMethod::SettleMove { .. }
        | RemovalMethod::TakenRecords { .. }
        | RemovalMethod::DeliverRemovedSpace { .. }
        | RemovalMethod::SettleRemovedMove { .. }
        | RemovalMethod::ReceiveMove { .. } => None,
    };
    let repository = match importing {
        Some(repository) => {
            const REFUSAL: &str = "scoped processes import only into their own repository";
            *repository = manager
                .coordination
                .own_repository(manager, caller, repository, REFUSAL)
                .await?;
            Some(manager.repositories.repository(&*repository).await?.id)
        }
        None => None,
    };
    manager
        .coordination
        .ensure_selected_reached(manager, caller, administered(method), Question::Control)
        .await?;
    let repository = match (administered(method), repository) {
        (Some(space), None) => {
            manager
                .coordination
                .space_repository(manager, space)
                .await?
        }
        (_, repository) => repository,
    };
    manager
        .coordination
        .administer(manager, caller, &*method, repository)
        .await?;
    Ok(administered(method))
}

/// The existing space `method`, which the `admin` permission governs, acts
/// on: one it moves or copies, or a restored workspace whose kept sessions
/// it drops.
fn administered(method: &mut RemovalMethod) -> Option<&mut SpaceSelector> {
    match method {
        RemovalMethod::ExportMovingSpace { space, .. }
        | RemovalMethod::CopySpace { space, .. }
        | RemovalMethod::EndMovedSpace { space, .. }
        | RemovalMethod::AbandonMove { space, .. }
        | RemovalMethod::DeliverMove { space, .. }
        | RemovalMethod::DeliverCopy { space, .. }
        | RemovalMethod::SettleMove { space, .. }
        | RemovalMethod::ReadHeldPackage { space, .. }
        | RemovalMethod::ReleaseHeldMove { space, .. }
        | RemovalMethod::DropRestoredSessions { space } => Some(space),
        RemovalMethod::StopTargets
        | RemovalMethod::StopSpace { .. }
        | RemovalMethod::CheckStop { .. }
        | RemovalMethod::StopProcesses { .. }
        | RemovalMethod::CheckRemoval { .. }
        | RemovalMethod::RemoveSpace { .. }
        | RemovalMethod::StartRemoval { .. }
        | RemovalMethod::AbsorbSpace(_)
        | RemovalMethod::RemoveWorktree { .. }
        | RemovalMethod::RestoreWorktree { .. }
        | RemovalMethod::Cleanup { .. }
        | RemovalMethod::RemovedSpaces
        | RemovalMethod::RemovedSpace { .. }
        | RemovalMethod::LocateRemovedSpace { .. }
        | RemovalMethod::RestoreSpace { .. }
        | RemovalMethod::ExportRemovedSpace { .. }
        | RemovalMethod::ImportPackage(_)
        | RemovalMethod::TakenRecords { .. }
        | RemovalMethod::DeliverRemovedSpace { .. }
        | RemovalMethod::SettleRemovedMove { .. }
        | RemovalMethod::ReceiveMove { .. } => None,
    }
}
