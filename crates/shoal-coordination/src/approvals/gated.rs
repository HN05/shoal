use anyhow::{Context, Result, bail, ensure};
use shoal_store::transitions::Transition;
use shoal_store::{Read, Write};

use crate::events::{self, EventKind};

use super::row::Selected;
use super::{
    ApprovalRequest, DecisionStatus, GateStep, proposals, row,
    store::{by_key, close},
};

/// Returns whether the gate decides the request.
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

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Handoff {
    Gives,
    Keeps,
    Refuses,
}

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

pub fn deciding(read: &Read<'_>) -> Result<Vec<ApprovalRequest>> {
    Ok(pending(read)?
        .into_iter()
        .filter(ApprovalRequest::gate_decides)
        .collect())
}

/// The gate's allows whose approval never started a push, as when the
/// daemon stopped between the two.
pub fn stranded(read: &Read<'_>) -> Result<Vec<ApprovalRequest>> {
    Ok(pending(read)?.into_iter().filter(is_stranded).collect())
}

fn is_stranded(request: &ApprovalRequest) -> bool {
    request.gate == Some(GateStep::Allowed) && request.operation.is_none()
}

fn pending(read: &Read<'_>) -> Result<Vec<ApprovalRequest>> {
    Selected::every(read.state())
        .filter(|request| request.status() == DecisionStatus::Pending)
        .requests(read)
}

fn with_gate(tx: &Write<'_>, key: &str) -> Result<ApprovalRequest> {
    let request = by_key(&tx.read(), key)?.context("the approval request no longer exists")?;
    ensure!(
        request.gate_decides(),
        "approval request {} is no longer the gate's to decide",
        request.number.approval()
    );
    Ok(request)
}

pub fn allow(tx: &Write<'_>, key: &str) -> Result<ApprovalRequest> {
    let mut request = with_gate(tx, key)?;
    request.gate = Some(GateStep::Allowed);
    row::write(tx, &request)?;
    Ok(request)
}

pub fn unjudged(tx: &Write<'_>, key: &str, reason: &str) -> Result<ApprovalRequest> {
    let mut request = with_gate(tx, key)?;
    request.gate = Some(GateStep::Unjudged {
        reason: reason.to_owned(),
    });
    row::write(tx, &request)?;
    Ok(request)
}

/// A restart never carries the allow out again. None once the request is no
/// longer pending.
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
