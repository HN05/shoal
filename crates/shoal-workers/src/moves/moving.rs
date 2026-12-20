//! The spaces end here only once the destination has them, so a failed move
//! leaves them here.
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

pub(super) struct Moving<'a> {
    pub(super) id: SpaceId,
    pub(super) name: SpaceName,
    pub(super) destination: &'a MoveDestination,
    pub(super) carrying: Carrying,
    pub(super) unsaved: UnsavedWork,
    pub(super) file: PathBuf,
    /// The space packs again under its move's record, as the move's finisher
    /// does.
    pub(super) again: bool,
    pub(super) ticket: MoveTicket,
    pub(super) worker: String,
}

/// A package for the command's standard output is the command's to copy, which
/// the move holds for it, before the space ends.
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

/// A failure leaves them here.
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

/// A file already holds it.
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

pub(super) fn refused_as(error: &anyhow::Error, code: ErrorCode) -> bool {
    error
        .downcast_ref::<RemoteError>()
        .is_some_and(|refusal| refusal.code == code)
}

/// The space's move is forgotten and its agents stay stopped here, since the
/// space may continue there.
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

fn both_places(destination: &MoveDestination, file: &Path, space: &SpaceSelector) -> String {
    let there = match super::packages::other_machine(destination) {
        Some(machine) => format!("on {machine}"),
        None => format!("in {}", file.display()),
    };
    format!(
        "Shoal exported {space} but could not remove the original. Verify that the copy {there} includes all your changes. Only then run shoal rm {space} on the source machine to remove the original"
    )
}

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

/// Warns when that fails, since `shoal resume` still resumes them.
async fn restore_here(caller: Caller<'_>, stopped: StoppedExecutions) {
    if let Err(error) = restore(caller, &stopped, &RestoringHere).await {
        super::warn(&format!(
            "warning: cannot resume the stopped agents; run shoal resume: {error:#}"
        ));
    }
}

/// Restores without a terminal to pick in, telling of what fails in its output.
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
