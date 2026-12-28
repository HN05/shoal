//! A removed space's package the daemon records as removed itself, since
//! nothing of it opens.
use crate::Spaces;
use crate::daemon::Daemon;
use std::process::Stdio;

use anyhow::{Context as _, Result, bail};
use shoal_ids::move_tickets::MoveTicket;
use shoal_protocol::protocol::{self, Body, Response};
use tokio::net::UnixStream;

use crate::restore::takeover_notes::{Left, taken_over_note};
use crate::time::UnixTime;
use crate::{
    model::Space,
    refusal::Reason,
    transfer::{Claim, ImportedMove},
    workers::{Worker, detached_command, internal_command},
    {alerts::AlertKind, frames::OperationGuard, log, restore::PackageInput},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::SpaceEvent;
use shoal_protocol::hub::packages::Departure;
use shoal_protocol::model::TakenOver;
use shoal_protocol::space_names::SpaceSelector;

pub struct Receiving {
    pub ticket: Option<MoveTicket>,
    pub resume: bool,
    pub from: String,
    pub removed: bool,
}

impl Spaces {
    pub async fn receive_move(
        &self,
        daemon: &dyn Daemon,
        mut stream: UnixStream,
        request_id: u64,
        receiving: Receiving,
        guard: OperationGuard,
    ) -> Result<()> {
        protocol::write(&mut stream, &Response::new(request_id, Body::Ok)).await?;
        if receiving.removed {
            return self
                .receive_removed(daemon, stream, request_id, receiving.ticket, guard)
                .await;
        }
        let (claim, _expected) = match &receiving.ticket {
            Some(ticket) => (
                Claim::Move(ticket.clone()),
                Some(self.arriving_moves.expect(ticket, receiving.from.clone())),
            ),
            None => (Claim::Plain, None),
        };
        let body = match self
            .import_moved(Package::Stream(&mut stream), &claim, receiving.resume)
            .await
        {
            Ok(mut imported) => {
                if let ImportedMove::Arrived { arrived, .. } = &mut imported {
                    (self.add_tree_elsewhere(daemon, &mut arrived.space)).await;
                }
                Body::ImportedMove(imported)
            }
            Err(error) => daemon.operations().failure(&error),
        };
        protocol::write(&mut stream, &Response::new(request_id, body)).await?;
        drop(guard);
        Ok(())
    }

    async fn receive_removed(
        &self,
        daemon: &dyn Daemon,
        stream: UnixStream,
        request_id: u64,
        ticket: Option<MoveTicket>,
        guard: OperationGuard,
    ) -> Result<()> {
        let replying = stream.into_std()?;
        let input = PackageInput::Connection(replying.try_clone()?);
        let imported = self.record_removed(daemon, input, ticket).await;
        replying.set_nonblocking(true)?;
        let mut stream = UnixStream::from_std(replying)?;
        let body = Body::ImportedMove(imported);
        protocol::write(&mut stream, &Response::new(request_id, body)).await?;
        drop(guard);
        Ok(())
    }

    async fn record_removed(
        &self,
        daemon: &dyn Daemon,
        input: PackageInput,
        ticket: Option<MoveTicket>,
    ) -> ImportedMove {
        // Only its claim at the hub lets its source forget it.
        let Some(ticket) = ticket else {
            return ImportedMove::Refused {
                error: "a removed space moves with a ticket".to_owned(),
            };
        };
        match self.import_removed(daemon, input, ticket).await {
            Ok(carried) => ImportedMove::Recorded { carried },
            Err(error) if Reason::of(&error) == Some(Reason::NotImported) => {
                ImportedMove::Refused {
                    error: format!("{error:#}"),
                }
            }
            Err(error) => ImportedMove::Failed {
                error: format!("{error:#}"),
            },
        }
    }

    /// Runs as the user, in this daemon's environment.
    pub(super) async fn import_moved(
        &self,
        input: Package<'_>,
        claim: &Claim,
        resume: bool,
    ) -> Result<ImportedMove> {
        let argv = internal_command(&self.paths, true, Worker::ImportMoved { claim, resume })?;
        let mut command = detached_command(&argv);
        let stdin = match &input {
            Package::Stream(_) => Stdio::piped(),
            Package::File(file) => Stdio::from(file.try_clone()?),
        };
        command
            .current_dir(&self.paths.home)
            .stdin(stdin)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env_remove(crate::env::EXECUTION_ID)
            .env_remove(crate::env::SCOPE_TOKEN);
        let mut child = command.spawn().context("start the import")?;
        let stdin = child.stdin.take();
        // An import that refuses the package stops reading it, and says why.
        let feeding = async move {
            if let (Package::Stream(stream), Some(mut stdin)) = (input, stdin) {
                let _ = tokio::io::copy(stream, &mut stdin).await;
            }
        };
        let (_, output) = tokio::join!(feeding, child.wait_with_output());
        reported(&output.context("run the import")?)
    }
}

pub(super) enum Package<'a> {
    Stream(&'a mut UnixStream),
    File(std::fs::File),
}

impl Spaces {
    /// Tells the agent of the space `id`, which the import of a move or a
    /// takeover here claimed, where it is now. The restore of that agent,
    /// which the import queues once the space is prepared, opens with the
    /// alert.
    pub(crate) async fn tell_arrival(&self, daemon: &dyn Daemon, id: &SpaceId) {
        if let Some((from, ())) = self.arriving_moves.opened(id) {
            self.tell_moved_here(daemon, id, &from, None).await;
        }
        if let Some((departed, taken_over)) = self.arriving_takeovers.opened(id) {
            let from = departed.machine.as_str();
            let left = match departed.departure {
                Departure::HandedOver => Left::HandedOver(from),
                Departure::WentDark => Left::Away(from),
            };
            (self.tell_moved_here(daemon, id, from, Some((&taken_over, left)))).await;
        }
    }

    pub(crate) async fn tell_moved_here(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        from: &str,
        taken_over: Option<(&TakenOver, Left<'_>)>,
    ) {
        if let Err(error) = self.log_move(id, from).await {
            log!("the move of space {id} from {from} is missing from its log: {error:#}");
        }
        let told = async {
            let space = self.space(&SpaceSelector::id(id)).await?;
            let mut text = arrived_message(&space, from);
            if let Some((taken_over, left)) = taken_over {
                let worktree = space.worktree().is_some();
                let note = taken_over_note(taken_over, left, worktree, UnixTime::now());
                text = format!("{text} {note}");
            }
            daemon
                .messages()
                .queue_agent_message(id, AlertKind::SpaceMoved, text)
                .await
        };
        if let Err(error) = told.await {
            log!("space {id}, which moved here from {from}, is untold: {error:#}");
        }
    }

    async fn log_move(&self, id: &SpaceId, from: &str) -> Result<()> {
        let (id, from) = (id.clone(), from.to_owned());
        (self.store)
            .write(move |tx| shoal_store::journal::append(tx, &id, SpaceEvent::Moved { from }))
            .await
    }
}

fn arrived_message(space: &Space, from: &str) -> String {
    let place = match space.worktree() {
        Some(workspace) => format!(", and its worktree is {}", workspace.path.display()),
        None => String::new(),
    };
    format!(
        "Your space moved here from machine {from}{place}; your session continues on this machine, so go on with your work here."
    )
}

pub fn reported(output: &std::process::Output) -> Result<ImportedMove> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let last = stdout.lines().rev().find(|line| !line.trim().is_empty());
    if let Some(imported) = last.and_then(|line| serde_json::from_str(line).ok()) {
        return Ok(imported);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    bail!(
        "the import here ended ({}) without saying how it went: {}",
        output.status,
        stderr.trim()
    )
}

#[cfg(test)]
mod tests;
