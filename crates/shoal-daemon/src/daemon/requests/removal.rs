//! The daemon's answers to [`RemovalMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
mod access;
pub(super) mod outputs;
use std::sync::Arc;

use anyhow::Result;

use tokio::net::UnixStream;

use super::super::{
    Manager,
    answer::{self, Answer},
    hub_moves::Receiving,
    restore::PackageInput,
    scope::Caller,
    spaces::MovePacking,
    target_checks::{AgentEvent, Checked, LifecycleEvent, TargetCheck},
};
use crate::{
    protocol::{self, Body, QueuedLaunches, RemovalMethod, Response},
    removal::InspectionPolicy,
    transfer::{PackageImport, PackageSource},
};
use shoal_agents::executions::SpaceStop;

/// Whether `method` moves a space through a lifecycle state that an exit
/// would interrupt, which an exit that waits for work in progress holds back.
fn changes_lifecycle(method: &RemovalMethod) -> bool {
    match method {
        RemovalMethod::StopSpace { .. }
        | RemovalMethod::RemoveSpace { .. }
        | RemovalMethod::StartRemoval { .. }
        | RemovalMethod::AbsorbSpace(_)
        | RemovalMethod::RemoveWorktree { .. }
        | RemovalMethod::RestoreWorktree { .. }
        | RemovalMethod::RestoreSpace { .. }
        | RemovalMethod::ExportMovingSpace { .. }
        | RemovalMethod::ImportPackage(_)
        | RemovalMethod::ReceiveMove { .. } => true,
        RemovalMethod::Cleanup { dry_run, .. } => !dry_run,
        RemovalMethod::StopTargets
        | RemovalMethod::CheckStop { .. }
        | RemovalMethod::StopProcesses { .. }
        | RemovalMethod::CheckRemoval { .. }
        | RemovalMethod::RemovedSpaces
        | RemovalMethod::RemovedSpace { .. }
        | RemovalMethod::LocateRemovedSpace { .. }
        | RemovalMethod::DropRestoredSessions { .. }
        | RemovalMethod::ExportRemovedSpace { .. }
        | RemovalMethod::CopySpace { .. }
        | RemovalMethod::ReadHeldPackage { .. }
        | RemovalMethod::ReleaseHeldMove { .. } => false,
        // A move in progress finishes, which an exit that waits for it
        // waits for.
        RemovalMethod::EndMovedSpace { .. }
        | RemovalMethod::AbandonMove { .. }
        | RemovalMethod::DeliverMove { .. }
        | RemovalMethod::DeliverCopy { .. }
        | RemovalMethod::SettleMove { .. }
        | RemovalMethod::TakenRecords { .. }
        | RemovalMethod::DeliverRemovedSpace { .. }
        | RemovalMethod::SettleRemovedMove { .. } => false,
    }
}

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: RemovalMethod,
    caller: &Caller,
) -> Result<Answer> {
    if changes_lifecycle(&method) {
        manager.gates.admit()?;
    }
    Ok(Answer::Body(match method {
        RemovalMethod::RemovedSpaces => {
            let listed = manager.spaces.restorable_spaces(&**manager, caller).await;
            return Ok(Answer::pages(listed, Body::RemovedSpaces));
        }
        RemovalMethod::RemovedSpace { space, parent } => Body::RemovedSpaces(vec![
            manager
                .spaces
                .restore_candidate(&**manager, &space, parent.as_ref(), caller)
                .await?,
        ]),
        RemovalMethod::LocateRemovedSpace { space } => Body::LocatedRemoved(Box::new(
            manager
                .spaces
                .locate_removed(&**manager, &space, caller)
                .await?,
        )),
        RemovalMethod::StopTargets => {
            let targets = manager
                .agents
                .stop_targets(&**manager, QueuedLaunches::Cancel)
                .await?;
            Body::Spaces(
                manager
                    .coordination
                    .spaces_below(&**manager, caller, targets)
                    .await?,
            )
        }
        RemovalMethod::StopSpace {
            space,
            acknowledge_unproven,
            launches,
            processes,
        } => {
            let stop = SpaceStop {
                acknowledge_unproven,
                launches,
                processes,
            };
            Body::StoppedSpace(
                (manager.agents)
                    .stop_space_at_request(&**manager, &space, stop)
                    .await?,
            )
        }
        RemovalMethod::CheckStop { space } => {
            // A chat has no lifecycle state that refuses a stop.
            if let Ok(workspace) = manager.spaces.space(&space).await?.into_workspace() {
                manager.agents.check_stop(&**manager, &workspace).await?
            }
            Body::Ok
        }
        RemovalMethod::StopProcesses {
            space,
            selection,
            requester,
        } => Body::StoppedProcesses(
            manager
                .spaces
                .stop_space_processes(&**manager, &space, selection, requester)
                .await?,
        ),
        RemovalMethod::CheckRemoval {
            space,
            include_changes,
        } => Body::RemovalCheck(Box::new(
            manager
                .spaces
                .check_manual_removal(&**manager, &space, include_changes)
                .await?,
        )),
        RemovalMethod::RemoveSpace {
            space,
            unsaved,
            keep_user_holds,
            above,
        } => {
            let inspection = InspectionPolicy::GitOnly;
            let releases = !keep_user_holds
                && (manager.coordination)
                    .releases_user_holds(&**manager, caller, &space)
                    .await?;
            Body::RemovalResult(match (above, releases) {
                (Some(above), _) => {
                    let confirmed = unsaved.children();
                    (manager.spaces.remove_as_child(
                        &**manager,
                        &space,
                        (above, !releases),
                        confirmed,
                    ))
                    .await?
                }
                (None, true) => {
                    manager
                        .spaces
                        .remove_selected(&**manager, &space, unsaved, inspection)
                        .await?
                }
                (None, false) => {
                    manager
                        .spaces
                        .remove_unheld(&**manager, &space, unsaved, inspection)
                        .await?
                }
            })
        }
        RemovalMethod::StartRemoval { space, unsaved } => {
            let release_holds = (manager.coordination)
                .releases_user_holds(&**manager, caller, &space)
                .await?;
            (manager.spaces.start_removal(
                &manager.daemon(),
                &space,
                unsaved,
                caller,
                release_holds,
            ))
            .await?;
            Body::Ok
        }
        RemovalMethod::RemoveWorktree { worktree } => {
            let found = manager.spaces.selected_worktree(&worktree)?;
            let removing = (manager.spaces).remove_worktree_for_all(
                &**manager,
                &found.id,
                Some(&caller.space_id),
            );
            Body::WorktreeGoes(removing.await?)
        }
        // Boxed, so the worktree creation it runs does not grow the future
        // every removal request shares, which overflowed a worker's stack.
        RemovalMethod::RestoreWorktree { worktree } => {
            let restoring =
                (manager.spaces).restore_worktree(&**manager, &worktree, Some(&caller.space_id));
            Body::RestoredWorktree(Box::new(Box::pin(restoring).await?))
        }
        RemovalMethod::AbsorbSpace(absorb) => Body::Absorbed(Box::new(
            manager
                .spaces
                .absorb_space(&manager.daemon(), &absorb, caller)
                .await?,
        )),
        RemovalMethod::Cleanup { dry_run, selection } => {
            Body::Cleanup(outputs::cleanup(manager, caller, dry_run, &selection).await?)
        }
        RemovalMethod::RestoreSpace { space, parent } => Body::RestoredSpace(Box::new(
            manager
                .spaces
                .restore_space(&**manager, &space, parent.as_ref(), caller)
                .await?,
        )),
        RemovalMethod::DropRestoredSessions { space } => {
            manager
                .spaces
                .drop_restored_sessions(&**manager, &space)
                .await?;
            Body::Ok
        }
        RemovalMethod::ExportRemovedSpace {
            space,
            file,
            carrying,
        } => Body::ExportedSpace(
            manager
                .spaces
                .export_removed_space(&**manager, &space, file, &carrying)
                .await?,
        ),
        RemovalMethod::CopySpace {
            space,
            checkpoint,
            file,
            carrying,
        } => Body::ExportedSpace(
            manager
                .spaces
                .copy_space(&**manager, &space, checkpoint, file, &carrying)
                .await?,
        ),
        RemovalMethod::ExportMovingSpace {
            space,
            unsaved,
            destination,
            carrying,
            again,
            ticket,
            worker,
        } => {
            let _step = manager.spaces.packing_step(&space, &worker).await?;
            let packing = MovePacking {
                unsaved,
                destination,
                carrying,
                again,
                ticket,
            };
            Body::ExportedSpace(
                manager
                    .spaces
                    .export_moving_space(&**manager, &space, packing)
                    .await?,
            )
        }
        RemovalMethod::EndMovedSpace {
            space,
            ticket,
            worker,
        } => {
            let _step = manager.spaces.claim_step(&space, worker.as_deref()).await?;
            Body::RemovalResult(
                (manager.spaces)
                    .end_moved_space(&**manager, &space, &ticket)
                    .await?,
            )
        }
        RemovalMethod::AbandonMove {
            space,
            reason,
            ticket,
            worker,
        } => {
            let _step = manager.spaces.worker_step(&worker).await?;
            Body::MoveAbandoned(
                (manager.spaces)
                    .abandon_move(&**manager, &space, &reason, &ticket)
                    .await?,
            )
        }
        RemovalMethod::DeliverMove {
            space,
            ticket,
            worker,
        } => {
            let _step = manager.spaces.worker_step(&worker).await?;
            Body::ImportedMove(
                (manager.spaces)
                    .deliver_move(&**manager, &space, &ticket)
                    .await?,
            )
        }
        RemovalMethod::DeliverCopy { space, destination } => Body::ImportedMove(
            manager
                .spaces
                .deliver_copy(&**manager, &space, &destination)
                .await?,
        ),
        RemovalMethod::SettleMove {
            space,
            ticket,
            worker,
        } => {
            let _step = manager.spaces.worker_step(&worker).await?;
            Body::MoveSettled(
                (manager.spaces)
                    .settle_move(&**manager, &space, &ticket)
                    .await?,
            )
        }
        RemovalMethod::TakenRecords { space, carrying } => {
            Body::RemovedSpaces(manager.spaces.taken_records(&space, &carrying).await?)
        }
        RemovalMethod::DeliverRemovedSpace {
            space,
            destination,
            carrying,
            ticket,
        } => Body::RemovedDelivered(
            manager
                .spaces
                .deliver_removed(&**manager, &space, &destination, &carrying, &ticket)
                .await?,
        ),
        RemovalMethod::SettleRemovedMove {
            space,
            carried,
            machine,
            ticket,
        } => Body::MoveSettled(
            manager
                .spaces
                .settle_removed_move(&**manager, &space, &carried, &machine, &ticket)
                .await?,
        ),
        RemovalMethod::ReleaseHeldMove { space, ticket } => {
            manager.spaces.release_held_move(&space, &ticket).await?;
            Body::Ok
        }
        RemovalMethod::ReadHeldPackage { space, of } => {
            let package = manager.spaces.held_package(&space, &of).await?;
            let manager = manager.clone();
            return Ok(Answer::connection(
                move |stream, request_id, guard| async move {
                    manager
                        .spaces
                        .send_held_package(stream, request_id, package, guard)
                        .await
                },
            ));
        }
        RemovalMethod::ImportPackage(import) => {
            return import_package(manager, *import, caller).await;
        }
        RemovalMethod::ReceiveMove {
            ticket,
            resume,
            from,
            removed,
        } => {
            let manager = manager.clone();
            let receiving = Receiving {
                ticket,
                resume,
                from,
                removed,
            };
            return Ok(Answer::connection(
                move |stream, request_id, guard| async move {
                    manager
                        .spaces
                        .receive_move(&*manager, stream, request_id, receiving, guard)
                        .await
                },
            ));
        }
    }))
}

/// Import the package `import` names: from its file, or from the request's
/// connection once the first reply asks for it.
async fn import_package(
    manager: &Arc<Manager>,
    import: PackageImport,
    caller: &Caller,
) -> Result<Answer> {
    let PackageSource::File(file) = &import.package else {
        let manager = manager.clone();
        let caller = caller.clone();
        return Ok(Answer::connection(
            move |stream, request_id, guard| async move {
                let _guard = guard;
                import_streamed(&manager, &import, &caller, stream, request_id).await
            },
        ));
    };
    let input = PackageInput::File(file.clone());
    let imported = manager
        .spaces
        .import_package(&**manager, &import, input, caller)
        .await?;
    Ok(Answer::Body(Body::ImportedPackage(Box::new(imported))))
}

/// Ask the client on `stream` for the package `import` streams, then answer
/// `request_id` with how its import went.
async fn import_streamed(
    manager: &Manager,
    import: &PackageImport,
    caller: &Caller,
    mut stream: UnixStream,
    request_id: u64,
) -> Result<()> {
    protocol::write(&mut stream, &Response::new(request_id, Body::Ok)).await?;
    let replying = stream.into_std()?;
    let input = PackageInput::Connection(replying.try_clone()?);
    let imported = manager
        .spaces
        .import_package(manager, import, input, caller)
        .await;
    replying.set_nonblocking(true)?;
    let mut stream = UnixStream::from_std(replying)?;
    let body = match imported {
        Ok(imported) => Body::ImportedPackage(Box::new(imported)),
        Err(error) => answer::failure(&error),
    };
    answer::reply(&mut stream, request_id, body).await
}

impl Checked for RemovalMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::CheckRemoval { .. } | Self::RemoveSpace { .. } | Self::StartRemoval { .. } => {
                Some(TargetCheck::Lifecycle(LifecycleEvent::Remove))
            }
            Self::AbsorbSpace(request) => Some(TargetCheck::Lifecycle(LifecycleEvent::Absorb {
                force: request.force,
            })),
            Self::ExportMovingSpace { again, .. } => {
                Some(TargetCheck::Lifecycle(LifecycleEvent::Move {
                    again: *again,
                }))
            }
            Self::RestoreSpace { .. } => Some(TargetCheck::Lifecycle(LifecycleEvent::Restore)),
            Self::CopySpace { .. }
            | Self::EndMovedSpace { .. }
            | Self::AbandonMove { .. }
            | Self::DeliverMove { .. }
            | Self::DeliverCopy { .. }
            | Self::ReadHeldPackage { .. }
            | Self::ReleaseHeldMove { .. }
            | Self::SettleMove { .. } => Some(TargetCheck::Space),
            Self::CheckStop { .. } | Self::StopSpace { .. } => {
                Some(TargetCheck::Agent(AgentEvent::Stop))
            }
            Self::StopProcesses { .. } => Some(TargetCheck::SettledSpace),
            Self::StopTargets
            | Self::RemoveWorktree { .. }
            | Self::RestoreWorktree { .. }
            | Self::Cleanup { .. }
            | Self::RemovedSpaces
            | Self::RemovedSpace { .. }
            | Self::LocateRemovedSpace { .. }
            | Self::DropRestoredSessions { .. }
            | Self::ExportRemovedSpace { .. }
            | Self::TakenRecords { .. }
            | Self::DeliverRemovedSpace { .. }
            | Self::SettleRemovedMove { .. }
            | Self::ImportPackage(..)
            | Self::ReceiveMove { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests;
