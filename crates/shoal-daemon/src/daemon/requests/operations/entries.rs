//! The operations a request names, as its caller may reach them, and the
//! reports of their workers, which the agents and spaces act on.
use shoal_daemon_base::callers::reach::Question;
use std::sync::Arc;

use anyhow::{Result, ensure};
use shoal_daemon_base::operations::{Entry, supervision::worker_id};

use crate::daemon::{Manager, scope::Caller};
use crate::protocol::operations::{OperationKind, OperationRef, Report, Step};
use crate::refusal::{Reason, Refusal};

/// Operation `id`, refusing a scoped caller one outside its tree that its
/// own space did not start.
pub(in crate::daemon) async fn operation(
    manager: &Manager,
    id: &str,
    caller: &Caller,
) -> Result<Arc<Entry>> {
    let entry = manager
        .operations
        .get(id)
        .ok_or_else(|| Refusal::new(Reason::NotFound, format!("operation {id} does not exist")))?;
    // One its own space started, such as a move after its space left this
    // machine, else one in a space its scope reaches.
    if !entry.started_by(caller) {
        let message = "scoped processes can only follow operations their space started or that work in their own space or one below it";
        (manager.coordination)
            .ensure_reaches_named(
                manager,
                caller,
                &entry.workspace,
                message.to_owned(),
                Question::Control,
            )
            .await?;
    }
    Ok(entry)
}

/// The operation `named` names, refusing a scoped caller one outside its
/// tree, and one that works in another space than the one it names. One
/// this machine does not run, named with a space it has none of, is
/// refused for that space's machine to answer; one it runs is its own
/// whatever became of its space, as a move's once the space left.
pub(in crate::daemon) async fn named_operation(
    manager: &Manager,
    named: &OperationRef,
    caller: &Caller,
) -> Result<Arc<Entry>> {
    let Some(space) = &named.space else {
        return operation(manager, &named.id, caller).await;
    };
    if manager.operations.get(&named.id).is_none() {
        manager.spaces.space(space).await?;
    }
    let entry = operation(manager, &named.id, caller).await?;
    let works_in = match space.given_id() {
        Some(id) => *id == entry.workspace,
        None => manager.spaces.select_space_id(space).await? == entry.workspace,
    };
    ensure!(
        works_in,
        Refusal::new(
            Reason::NotFound,
            format!("operation {} does not work in space {space}", named.id)
        )
    );
    Ok(entry)
}

pub(super) async fn authorize_worker(
    manager: &Manager,
    worker: &str,
    caller: &Caller,
) -> Result<()> {
    let (id, attempt) = worker_id(worker)?;
    operation(manager, id, caller).await?.check_worker(attempt)
}

pub(in crate::daemon) async fn report(
    manager: &Manager,
    id: &str,
    report: Report,
    caller: &Caller,
) -> Result<()> {
    let (id, attempt) = worker_id(id)?;
    let entry = operation(manager, id, caller).await?;
    let supervised = entry.worker_report(attempt, &report)?;
    // A held worktree's setup lets none of its space's own waits go.
    if matches!(report, Report::Step(Step::PostSetupEnded))
        && !manager.spaces.prepares_held_worktree(id)
    {
        (manager.agents)
            .release_setup_waits(manager, &entry.workspace)
            .await?;
    }
    if supervised {
        return Ok(());
    }
    match report {
        Report::Step(step) => entry.report_step(step),
        Report::Ended(ended) => {
            // Kept first, so what reads the end while it is told finds it.
            entry.report_end(ended.clone());
            match entry.kind {
                OperationKind::FinishMove => {
                    manager.spaces.tell_finished_move(manager, &ended).await
                }
                OperationKind::Move => {
                    (manager.spaces)
                        .tell_move_after_turn(manager, id, &ended)
                        .await
                }
                OperationKind::Prepare
                | OperationKind::OpenPull
                | OperationKind::Merge
                | OperationKind::Unmerge
                | OperationKind::Push
                | OperationKind::Revert => {}
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
