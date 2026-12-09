//! The requests the gate decides.
use anyhow::{Context, Result, bail, ensure};
use shoal_store::transitions::Transition;
use shoal_store::{Read, Write};

use crate::events::{self, EventKind};

use super::row::Selected;
use super::{
    ApprovalRequest, DecisionStatus, GateStep, proposals, row,
    store::{by_key, close},
};

/// Hand the request stored under `key` to the gate when [`handoff`] gives
/// it; whether the gate then decides it.
pub fn give_gate(tx: &Write<'_>, key: &str) -> Result<bool> {
    let Some(mut request) = by_key(&tx.read(), key)? else {
        return Ok(false);
    };
    match handoff(&request) {
        Handoff::Gives => {
            request.gate = Some(GateStep::Deciding);
            row::write(tx, &request)?;
            Ok(true)
        }
        Handoff::Keeps => Ok(true),
        Handoff::Refuses => Ok(false),
    }
}

/// What handing a request to the gate does.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Handoff {
    /// The gate takes the request and decides it.
    Gives,
    /// The gate already decides the request.
    Keeps,
    /// The request is not the gate's to decide: it was decided, a space
    /// above its own decides it, the gate already judged it, or an approval
    /// that came before its announcement started its push.
    Refuses,
}

/// What handing `request` to the gate does.
pub(super) fn handoff(request: &ApprovalRequest) -> Handoff {
    if request.gate_decides() {
        Handoff::Keeps
    } else if request.status == DecisionStatus::Pending
        && !request.routed
        && request.gate.is_none()
        && request.operation.is_none()
    {
        Handoff::Gives
    } else {
        Handoff::Refuses
    }
}

/// The pending requests the gate is deciding, in the order they were made.
pub fn deciding(read: &Read<'_>) -> Result<Vec<ApprovalRequest>> {
    Ok(pending(read)?
        .into_iter()
        .filter(ApprovalRequest::gate_decides)
        .collect())
}

/// The pending requests the gate allowed whose approval never started a
/// push, as when the daemon stopped between the two, in the order they
/// were made.
pub fn stranded(read: &Read<'_>) -> Result<Vec<ApprovalRequest>> {
    Ok(pending(read)?.into_iter().filter(is_stranded).collect())
}

/// Whether the gate allowed `request` without its approval starting an
/// operation.
fn is_stranded(request: &ApprovalRequest) -> bool {
    request.gate == Some(GateStep::Allowed) && request.operation.is_none()
}

/// The pending requests, in the order they were made.
fn pending(read: &Read<'_>) -> Result<Vec<ApprovalRequest>> {
    Selected::every(read.state())
        .filter(|request| request.status() == DecisionStatus::Pending)
        .requests(read)
}

/// The request stored under `key` while the gate still decides it.
fn with_gate(tx: &Write<'_>, key: &str) -> Result<ApprovalRequest> {
    let request = by_key(&tx.read(), key)?.context("the approval request no longer exists")?;
    ensure!(
        request.gate_decides(),
        "approval request {} is no longer the gate's to decide",
        request.number.approval()
    );
    Ok(request)
}

/// Record that the gate allowed the request stored under `key`, which its
/// approval then carries out.
pub fn allow(tx: &Write<'_>, key: &str) -> Result<ApprovalRequest> {
    let mut request = with_gate(tx, key)?;
    request.gate = Some(GateStep::Allowed);
    row::write(tx, &request)?;
    Ok(request)
}

/// Record that the gate could not judge the request stored under `key`, for
/// `reason`, so it takes the normal route.
pub fn unjudged(tx: &Write<'_>, key: &str, reason: &str) -> Result<ApprovalRequest> {
    let mut request = with_gate(tx, key)?;
    request.gate = Some(GateStep::Unjudged {
        reason: reason.to_owned(),
    });
    row::write(tx, &request)?;
    Ok(request)
}

/// Record that the allow of the pending request stored under `key` could not
/// be carried out, for `error`, so it takes the normal route and a restart
/// never carries it out again; `None` once it is no longer pending.
pub fn unapplied(tx: &Write<'_>, key: &str, error: &str) -> Result<Option<ApprovalRequest>> {
    let Some(mut request) = by_key(&tx.read(), key)? else {
        return Ok(None);
    };
    if request.status != DecisionStatus::Pending {
        return Ok(None);
    }
    request.gate = Some(GateStep::Unapplied {
        error: error.to_owned(),
    });
    row::write(tx, &request)?;
    Ok(Some(request))
}

/// Record the gate's denial of the request stored under `key`: a proposal
/// goes as a decided one does, and any other request stays as denied but
/// no longer current, so asking again makes a new request.
pub fn deny(tx: &Write<'_>, key: &str) -> Result<ApprovalRequest> {
    let request = with_gate(tx, key)?;
    let number = request.number;
    let denied = ApprovalRequest {
        status: DecisionStatus::Denied,
        decided_at: Some(crate::time::UnixTime::now()),
        active: false,
        ..request
    };
    let moved = match denied.target.is_proposal() {
        true => proposals::conclude(tx, &denied.key, denied.status)?,
        false => close(
            tx,
            denied.clone(),
            &[DecisionStatus::Pending],
            denied.status,
        )?,
    };
    match moved {
        Transition::Moved => {}
        Transition::Stale(status) => {
            bail!(
                "approval request {number} is {status}: the gate no longer decides it",
                number = number.approval()
            )
        }
        Transition::Gone => bail!(
            "approval request {number} no longer exists",
            number = number.approval()
        ),
    }
    events::record_approval(tx, EventKind::ApprovalDecided, &denied)?;
    Ok(denied)
}

/// Record that the gate passed the request stored under `key` on, with its
/// reason and the case it quoted, for the normal route to take.
pub fn escalate(tx: &Write<'_>, key: &str, reason: &str, rule: &str) -> Result<ApprovalRequest> {
    let mut request = with_gate(tx, key)?;
    request.gate = Some(GateStep::Escalated {
        reason: reason.to_owned(),
        rule: rule.to_owned(),
    });
    row::write(tx, &request)?;
    Ok(request)
}

#[cfg(test)]
mod tests;
