//! The notices of a request's routing, decision and withdrawal, recorded in
//! the transaction of the change they report, as
//! `docs/design/coordination.md` describes.
use anyhow::Result;
use shoal_daemon_base::notifications::Alerted;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::notices::{Fallback, HandBack};
use shoal_store::Write;

use super::{ApprovalRequest, DecisionStatus, row, store::by_key, text::RequestText};
use crate::{
    alerts::{NewAlert, tell_space_in},
    daemon::Records,
    follow_ups::FollowUps,
    log,
    notifications::{self, About, AlertKind},
};

/// Announce `request` to its decider, or to the user, for whom space 0
/// holds it. A decider that cannot take it gives it back to the user.
/// Returns the request as it then stands.
pub(super) fn announce(
    tx: &Write<'_>,
    records: &dyn Records,
    request: ApprovalRequest,
) -> Result<(ApprovalRequest, FollowUps)> {
    let Some(decider) = request.decider.clone() else {
        let alerted = ask_user(tx, &request)?;
        return Ok((request, alerted.into()));
    };
    let fallback = Fallback::HandBack(Box::new(HandBack {
        approval: request.key.clone(),
        decider: decider.clone(),
    }));
    let message = request.routed_message();
    match tell_space_in(
        tx,
        records,
        &decider,
        AlertKind::ApprovalRequested,
        message,
        fallback,
    )? {
        Some(alerted) => Ok((request, alerted.into())),
        None => {
            let held = ApprovalRequest {
                decider: None,
                ..request
            };
            row::write(tx, &held)?;
            let alerted = ask_user(tx, &held)?;
            Ok((held, alerted.into()))
        }
    }
}

/// Announce `routed` again where it waits, unless it was decided,
/// withdrawn or routed elsewhere meanwhile.
pub(super) fn announce_again(
    tx: &Write<'_>,
    records: &dyn Records,
    routed: &ApprovalRequest,
) -> Result<FollowUps> {
    match holding(tx, &routed.key, routed.decider.as_ref())? {
        Some(stored) => Ok(announce(tx, records, stored)?.1),
        None => Ok(FollowUps::default()),
    }
}

/// Give the request `key` back to the user from `decider`, which could not
/// take it, or which none was found for, and ask the user. Leaves alone a
/// request decided, withdrawn or routed elsewhere meanwhile.
pub(super) fn hand_back(tx: &Write<'_>, key: &str, decider: Option<&SpaceId>) -> Result<FollowUps> {
    let Some(mut stored) = holding(tx, key, decider)? else {
        return Ok(FollowUps::default());
    };
    let released = stored.passage.released_above.take();
    if stored.decider.take().is_some() || released.is_some() {
        row::write(tx, &stored)?;
    }
    Ok(ask_user(tx, &stored)?.into())
}

/// The stored request `key` while it still waits for `decider`.
fn holding(
    tx: &Write<'_>,
    key: &str,
    decider: Option<&SpaceId>,
) -> Result<Option<ApprovalRequest>> {
    let stored = by_key(&tx.read(), key)?;
    Ok(stored.filter(|stored| {
        stored.status == DecisionStatus::Pending && stored.decider.as_ref() == decider
    }))
}

/// Tell the requester of `decided` its decision, except where its command
/// waits for the decision itself.
pub(super) fn tell_requester(
    tx: &Write<'_>,
    records: &dyn Records,
    decided: &ApprovalRequest,
) -> Result<FollowUps> {
    if decided.awaited() {
        return Ok(FollowUps::default());
    }
    let (requester, message) = (&decided.space_id, decided.decision_message());
    let kind = AlertKind::ApprovalDecided;
    match tell_space_in(tx, records, requester, kind, message, Fallback::Log)? {
        Some(alerted) => Ok(alerted.into()),
        None => {
            log!(
                "approval {} decided without telling its requester",
                decided.number.approval()
            );
            Ok(FollowUps::default())
        }
    }
}

/// Tell the decider of `withdrawn` that it needs no decision, or the user
/// where no decider takes it.
pub(super) fn announce_withdrawal(
    tx: &Write<'_>,
    records: &dyn Records,
    withdrawn: &ApprovalRequest,
) -> Result<FollowUps> {
    let message = withdrawn.withdrawal_notification();
    if let Some(decider) = &withdrawn.decider {
        let told = format!("{}: {message}", withdrawn.space_name());
        let kind = AlertKind::ApprovalWithdrawn;
        if let Some(alerted) = tell_space_in(tx, records, decider, kind, told, Fallback::User)? {
            return Ok(alerted.into());
        }
    }
    let about = About {
        name: withdrawn.space.clone(),
        id: Some(withdrawn.space_id.clone()),
        subject: None,
    };
    let alert = NewAlert::shoal(AlertKind::ApprovalWithdrawn, about, message);
    Ok(for_user(tx, &alert)?.into())
}

/// The user's notice of `request`, which its withdrawal retracts by its
/// key.
fn ask_user(tx: &Write<'_>, request: &ApprovalRequest) -> Result<Alerted> {
    let about = About {
        name: request.space.clone(),
        id: Some(request.space_id.clone()),
        subject: Some(request.key.clone()),
    };
    let alert = NewAlert::shoal(AlertKind::ApprovalRequested, about, request.notification());
    for_user(tx, &alert)
}

fn for_user(tx: &Write<'_>, alert: &NewAlert) -> Result<Alerted> {
    let recorded = notifications::insert(tx, alert)?;
    Ok(Alerted {
        user: recorded.new,
        ..Alerted::default()
    })
}

#[cfg(test)]
mod tests;
