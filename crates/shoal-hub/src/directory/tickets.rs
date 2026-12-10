//! The outcome of each move's ticket through the hub: claimed, once the
//! destination claimed the space with it, or fenced, once the source
//! settled the move before any such claim. A fenced ticket refuses later
//! claims that carry it, so the space never runs on both machines.
use shoal_store::operation_kinds;
use shoal_store::{State, Write};
use std::time::Duration;

use anyhow::{Result, bail};
use shoal_ids::{member_ids::MemberId, move_tickets::MoveTicket, space_ids::SpaceId};

use super::records;
use crate::operations::{MachineOperation, MachineOperationKind, MachineOperations, Ticket};
use crate::time::UnixTime;

/// How long a ticket's outcome stays recorded: far longer than an import
/// takes from its package's end to its claim.
const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);

shoal_states::states! {
    /// The outcome of a move's ticket.
    TicketOutcome {
        /// The destination claimed the space with the ticket.
        Claimed => "claimed",
        /// The source settled the move before any claim with the ticket,
        /// so the hub refuses its claims.
        Fenced => "fenced",
    }
}

shoal_store::operation_lifecycle! {
    /// A move's ticket, whose outcome never changes once recorded.
    pub(super) TicketSteps(TicketOutcome) of MachineOperations
    where kind = MachineOperationKind::MoveTicket {}
}

/// What a claim with a ticket whose outcome is `recorded` records: a
/// claim repeated after its answer went missing records nothing new.
/// Refuses a fenced ticket.
fn claimed(recorded: Option<TicketOutcome>) -> Result<Option<TicketOutcome>> {
    match recorded {
        Some(TicketOutcome::Fenced) => {
            bail!("the machine the space moves from gave the move up, and the space stays there")
        }
        Some(TicketOutcome::Claimed) => Ok(None),
        None => Ok(Some(TicketOutcome::Claimed)),
    }
}

/// How a settle of a ticket whose outcome is `recorded` goes, while the
/// destination `holds` the space or not: whether the destination has the
/// space, and the outcome to record.
fn settled(recorded: Option<TicketOutcome>, holds: bool) -> (bool, Option<TicketOutcome>) {
    match recorded {
        Some(outcome) => (outcome == TicketOutcome::Claimed, None),
        None if holds => (true, Some(TicketOutcome::Claimed)),
        None => (false, Some(TicketOutcome::Fenced)),
    }
}

/// Record that `member` claims the space `id` with `ticket`, refusing a
/// ticket its move's source settled without that claim.
pub(super) fn record_claim(
    tx: &Write<'_>,
    member: &MemberId,
    id: &SpaceId,
    ticket: &MoveTicket,
) -> Result<()> {
    expire(tx);
    let recorded = outcome(&tx.state(), member, id, ticket)?;
    if let Some(outcome) = claimed(recorded)? {
        start(tx, member, id, ticket, outcome)?;
    }
    Ok(())
}

/// Settle the move `ticket` of the space `id` to `member`: whether
/// `member` claimed the space with it, or has it since its claim; when
/// not, refuse its claims that carry the ticket from now on.
pub(super) fn settle(
    tx: &Write<'_>,
    id: &SpaceId,
    member: &MemberId,
    ticket: &MoveTicket,
) -> Result<bool> {
    expire(tx);
    let recorded = outcome(&tx.state(), member, id, ticket)?;
    let holds = super::space_claims::claimed_by(&tx.state(), id, member)
        || records::holder(&tx.state(), id).as_ref() == Some(member);
    let (arrived, outcome) = settled(recorded, holds);
    if let Some(outcome) = outcome {
        start(tx, member, id, ticket, outcome)?;
    }
    Ok(arrived)
}

/// The recorded outcome of `ticket`, a move to `member`, for the space
/// `id`: a package's records share its ticket, and each has an outcome of
/// its own.
fn outcome(
    state: &State,
    member: &MemberId,
    id: &SpaceId,
    ticket: &MoveTicket,
) -> Result<Option<TicketOutcome>> {
    let mut found = None;
    for operation in operation_kinds::of_subject::<MachineOperations>(state, member) {
        let MachineOperation::MoveTicket(recorded) = &operation.record else {
            continue;
        };
        let ours = recorded.ticket == *ticket && recorded.space == *id;
        if operation.kind == MachineOperationKind::MoveTicket && ours {
            found = Some(operation.state()?);
        }
    }
    Ok(found)
}

fn start(
    tx: &Write<'_>,
    member: &MemberId,
    id: &SpaceId,
    ticket: &MoveTicket,
    outcome: TicketOutcome,
) -> Result<()> {
    let record = MachineOperation::MoveTicket(Ticket {
        ticket: ticket.clone(),
        space: id.clone(),
    });
    let kind = MachineOperationKind::MoveTicket;
    MachineOperations::start(tx, member, kind, outcome, record);
    Ok(())
}

/// Forget the outcomes recorded longer than [`KEPT`] ago.
fn expire(tx: &Write<'_>) {
    let before = UnixTime::now() - KEPT;
    let state = tx.state();
    let tickets =
        operation_kinds::of_kind::<MachineOperations>(&state, MachineOperationKind::MoveTicket);
    for ticket in tickets
        .into_iter()
        .filter(|ticket| ticket.created_at < before)
    {
        MachineOperations::finish(tx, ticket.id);
    }
}

#[cfg(test)]
mod tests;
