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
            RemovalMethod::CheckRemoval { space, .. } => {
                confine_target(manager, caller, space, need).await?;
                Ok(None)
            }
            RemovalMethod::RemoveSpace { space, .. }
            | RemovalMethod::StartRemoval { space, .. } => Ok(Some(space)),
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
            RemovalMethod::RemoveWorktree { worktree } => {
                let found = manager.spaces.selected_worktree(worktree)?;
                (manager.coordination)
                    .ensure_removes_worktree(manager, caller, &found.id)
                    .await?;
                Ok(None)
            }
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
            RemovalMethod::StopTargets => Ok(None),
            RemovalMethod::StopSpace { space, .. } => Ok(Some(space)),
            // A scoped caller's shells and their commands descend from its
            // execution, which keeps them.
            RemovalMethod::StopProcesses { space, .. } => Ok(Some(space)),
            RemovalMethod::CheckStop { space } => Ok(Some(space)),
            RemovalMethod::RemovedSpaces => Ok(None),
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

async fn moves_to_joined_machine(
    manager: &Manager,
    caller: &Caller,
    method: &mut RemovalMethod,
) -> Result<bool> {
    match method {
        RemovalMethod::ExportMovingSpace { destination, .. } => {
            Ok(matches!(destination, MoveDestination::Machine(_)))
        }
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
            manager.spaces.moves_to_joined_machine(space).await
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
