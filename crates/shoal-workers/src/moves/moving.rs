//! Moving one space with the spaces it carries. The spaces end here only
//! once the destination has them, so a failed move leaves them here.
use std::path::{Path, PathBuf};

use anyhow::Result;

use super::{
    Steps,
    checks::Checked,
    ssh::{ImportFailure, Remote},
};
use crate::{
    caller::Caller,
    client::{connection::CommandPaths, output::batch::Failure},
    model::Space,
    protocol::{ErrorCode, RemoteError, operations::Step},
    resume::{Resuming, stopped::restore},
};
use shoal_core::execution::recovery::SavedSession;
use shoal_core::transfer::{
    Arrived, Carrying, ExportedSpace, Manifest, MoveDestination, MoveOrder, SpaceMoved,
    SshDestination, StoppedExecutions,
};
use shoal_ids::{move_tickets::MoveTicket, space_ids::SpaceId};
use shoal_protocol::removal::{RemovalResult, UnsavedWork};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

/// One space on its move: where its package goes on the way, which of the
/// spaces below it go with it, and what its end here may delete.
pub(super) struct Moving<'a> {
    pub(super) id: SpaceId,
    pub(super) name: SpaceName,
    pub(super) destination: &'a MoveDestination,
    pub(super) carrying: Carrying,
    pub(super) unsaved: UnsavedWork,
    pub(super) file: PathBuf,
    /// Whether it packs again under its move's record, as the move's
    /// finisher does.
    pub(super) again: bool,
    /// The ticket of its move, which each of the move's steps names.
    pub(super) ticket: MoveTicket,
    /// The operation whose worker moves it, which the daemon started.
    pub(super) worker: String,
}

/// Move the `checked` space with the spaces it carries, as `order` says,
/// under the claim the daemon holds for this worker. Its package goes to
/// `file` on the way, and `steps` hears how far it got. A package for the
/// command's standard output is the command's to copy, which the move holds
/// for it, before the space ends.
pub(super) async fn move_one(
    caller: Caller<'_>,
    order: &MoveOrder,
    (checked, file): (Checked, PathBuf),
    steps: &impl Steps,
) -> Result<SpaceMoved> {
    let moving = Moving {
        id: checked.id().clone(),
        name: checked.name().clone(),
        destination: &order.destination,
        carrying: order.carrying(),
        unsaved: checked.unsaved(),
        file,
        again: false,
        ticket: MoveTicket::generate(),
        worker: steps.worker().to_owned(),
    };
    // Whoever takes its package ends it.
    if let MoveDestination::Client { .. } | MoveDestination::Held = moving.destination {
        let exported = pack(caller, &moving, steps).await?;
        return Ok(moving.packed(exported));
    }
    move_packed(caller, &moving, steps).await
}

/// Pack the `moving` space, deliver its package and end it here.
pub(super) async fn move_packed(
    caller: Caller<'_>,
    moving: &Moving<'_>,
    steps: &impl Steps,
) -> Result<SpaceMoved> {
    let exported = pack(caller, moving, steps).await?;
    let mut moved = deliver_and_end(caller, moving, Some(exported.manifest), steps).await?;
    moved.warnings = exported.warnings;
    Ok(moved)
}

/// Have the daemon record the move of the `moving` space, stop its agents
/// and those of the spaces that go with it, and write their package; a
/// failure leaves them here.
async fn pack(
    caller: Caller<'_>,
    moving: &Moving<'_>,
    steps: &impl Steps,
) -> Result<ExportedSpace> {
    let paths = caller.paths;
    steps.reached(Step::MovePacking).await;
    let space = SpaceSelector::id(&moving.id);
    let (unsaved, carrying) = (moving.unsaved.clone(), moving.carrying.clone());
    let destination = moving.destination.clone();
    let recorded = (moving.again, moving.ticket.clone(), moving.worker.clone());
    let packing = crate::client::transfer::export_moving(
        paths,
        space,
        unsaved,
        destination,
        carrying,
        recorded,
    );
    match packing.await {
        Ok(exported) => Ok(exported),
        // That move is another's to finish.
        Err(error) if refused_as(&error, ErrorCode::MoveInProgress) => Err(error),
        Err(error) => Err(stays_here(caller, moving, error).await),
    }
}

/// Deliver the package of the `moving` space, which `manifest` describes
/// where known, and end the space here once its destination has it.
pub(super) async fn deliver_and_end(
    caller: Caller<'_>,
    moving: &Moving<'_>,
    manifest: Option<Manifest>,
    steps: &impl Steps,
) -> Result<SpaceMoved> {
    let paths = caller.paths;
    let arrived = deliver(caller, moving, steps).await?;
    let removal = end(paths, moving, steps).await?;
    Ok(moving.moved(manifest, removal, arrived))
}

impl Moving<'_> {
    /// The report of this space, packed as `exported`, which has not ended
    /// here.
    fn packed(&self, exported: ExportedSpace) -> SpaceMoved {
        SpaceMoved {
            id: self.id.clone(),
            name: self.name.clone(),
            ticket: Some(self.ticket.clone()),
            manifest: Some(exported.manifest),
            file: Some(self.file.clone()),
            removal: None,
            arrived: None,
            warnings: exported.warnings,
        }
    }

    /// The report of this space, whose package `manifest` describes where
    /// known, once it ended here with `removal`, where it `arrived` on
    /// another machine.
    pub(super) fn moved(
        &self,
        manifest: Option<Manifest>,
        removal: RemovalResult,
        arrived: Option<Arrived>,
    ) -> SpaceMoved {
        let shipped = self.destination.machine().is_some();
        SpaceMoved {
            id: self.id.clone(),
            name: self.name.clone(),
            ticket: Some(self.ticket.clone()),
            manifest,
            file: (!shipped).then(|| self.file.clone()),
            removal: Some(removal),
            arrived,
            warnings: Vec::new(),
        }
    }
}

/// End the `moving` space here, which its destination has.
pub(super) async fn end(
    paths: &CommandPaths,
    moving: &Moving<'_>,
    steps: &impl Steps,
) -> Result<RemovalResult> {
    steps.reached(Step::MoveEnding).await;
    let (space, ticket) = (SpaceSelector::id(&moving.id), moving.ticket.clone());
    let ending = (ticket, Some(moving.worker.clone()));
    let ended = crate::client::transfer::end_moved(paths, space, ending).await;
    match ended {
        Ok(removal) => Ok(removal),
        Err(error) => {
            let space = crate::client::spaces::shown(paths, &moving.id).await;
            Err(error.context(both_places(moving.destination, &moving.file, &space)))
        }
    }
}

/// Hand the package of the `moving` space to its destination: import it
/// on another machine, which reports where it arrived where it can; a file
/// already holds it.
async fn deliver(
    caller: Caller<'_>,
    moving: &Moving<'_>,
    steps: &impl Steps,
) -> Result<Option<Arrived>> {
    match moving.destination {
        MoveDestination::Ssh(destination) => {
            steps.reached(Step::MoveDelivering).await;
            import_over_ssh(caller, destination, moving).await.map(Some)
        }
        MoveDestination::Machine(destination) => {
            steps.reached(Step::MoveDelivering).await;
            super::joined::deliver(caller, moving, destination, steps).await
        }
        MoveDestination::File { .. }
        | MoveDestination::Directory { .. }
        | MoveDestination::Client { .. }
        | MoveDestination::Held => Ok(None),
    }
}

/// Import the package of the `moving` space on the machine `ssh` reaches
/// at `destination`, which reports where it arrived.
async fn import_over_ssh(
    caller: Caller<'_>,
    destination: &SshDestination,
    moving: &Moving<'_>,
) -> Result<Arrived> {
    let paths = caller.paths;
    let remote = Remote::new(destination);
    match remote.import(&moving.file).await {
        Ok(arrived) => Ok(arrived),
        Err(ImportFailure::Refused(error)) => Err(stays_here(caller, moving, error).await),
        Err(ImportFailure::Unknown(error)) => {
            Err(maybe_there(paths, moving, remote.host(), error).await)
        }
    }
}

/// Whether the daemon refused `error`'s request with `code`.
pub(super) fn refused_as(error: &anyhow::Error, code: ErrorCode) -> bool {
    error
        .downcast_ref::<RemoteError>()
        .is_some_and(|refusal| refusal.code == code)
}

/// `error`, which left it unknown whether `holder`, another machine or what
/// read its package, has the `moving` space. Its move is forgotten and its
/// agents stay stopped here, since the space may continue there.
pub(super) async fn maybe_there(
    paths: &CommandPaths,
    moving: &Moving<'_>,
    holder: &str,
    error: anyhow::Error,
) -> anyhow::Error {
    let (space, reason) = (SpaceSelector::id(&moving.id), format!("{error:#}"));
    let giving_up = (moving.ticket.clone(), moving.worker.clone());
    let abandoning = crate::client::transfer::abandon_move(paths, space, reason, giving_up);
    if let Err(abandoned) = abandoning.await {
        super::warn(&format!("warning: {abandoned:#}"));
    }
    let space = crate::client::spaces::shown(paths, &moving.id).await;
    error.context(format!(
        "Shoal could not confirm whether {holder} received {space}. Its agents remain stopped on the source machine. Check the destination first. If the destination has all your work, run shoal rm {space} on the source machine to remove the original. If the transfer never arrived, run shoal resume {space} on the source machine"
    ))
}

/// What a move to `destination` of the space `space` selects, whose package
/// went to `file`, says when the space could not end here after all.
fn both_places(destination: &MoveDestination, file: &Path, space: &SpaceSelector) -> String {
    let there = match super::packages::other_machine(destination) {
        Some(machine) => format!("on {machine}"),
        None => format!("in {}", file.display()),
    };
    format!(
        "Shoal exported {space} but could not remove the original. Verify that the copy {there} includes all your changes. Only then run shoal rm {space} on the source machine to remove the original"
    )
}

/// `error`, which kept the `moving` space here, once its move is forgotten
/// and the agents the move stopped restore here.
pub(super) async fn stays_here(
    caller: Caller<'_>,
    moving: &Moving<'_>,
    error: anyhow::Error,
) -> anyhow::Error {
    let paths = caller.paths;
    let (space, reason) = (SpaceSelector::id(&moving.id), format!("{error:#}"));
    let giving_up = (moving.ticket.clone(), moving.worker.clone());
    match crate::client::transfer::abandon_move(paths, space, reason, giving_up).await {
        Ok(stopped) => restore_here(caller, stopped).await,
        Err(abandoned) => super::warn(&format!("warning: {abandoned:#}")),
    }
    error.context("the space remains on the source machine")
}

/// Have the daemon queue the restores of the agents among `stopped`,
/// warning when that fails, since `shoal resume` still resumes them.
async fn restore_here(caller: Caller<'_>, stopped: StoppedExecutions) {
    if let Err(error) = restore(caller, &stopped, &RestoringHere).await {
        super::warn(&format!(
            "warning: cannot resume the stopped agents; run shoal resume: {error:#}"
        ));
    }
}

/// How a move restores here the agents it stopped: without a terminal to
/// pick in, telling of what fails in its output.
struct RestoringHere;

impl Resuming for RestoringHere {
    fn pick_agent(&self, _agents: &[SavedSession], _labels: &[String]) -> Result<SavedSession> {
        anyhow::bail!("multiple stopped agents; run shoal resume to pick one")
    }

    fn stopped_commands(&self, space: &Space, commands: &[Vec<String>]) {
        let mut message = format!(
            "warning: {} stopped these commands, which were not restarted:",
            space.name
        );
        for command in commands {
            message.push_str(&format!("\n  {}", crate::shell::quote(command)));
        }
        super::warn(&message);
    }

    fn failed(&self, space: &str, error: &anyhow::Error) -> Failure {
        super::warn(&format!(
            "warning: cannot resume {space}; run shoal resume: {error:#}"
        ));
        Failure {
            workspace: space.to_owned(),
            error: format!("{error:#}"),
        }
    }
}

#[cfg(test)]
mod tests;
