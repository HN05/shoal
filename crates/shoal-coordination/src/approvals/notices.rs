use anyhow::Result;
use shoal_daemon_base::notifications::Alerted;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use super::{ApprovalRequest, DecisionStatus, row, store::by_key, text::RequestText};
use crate::{
    alerts::NewAlert,
    follow_ups::FollowUps,
    notifications::{self, About, AlertKind},
};

/// Give the request `key` back to the user from `decider`, which could not
/// take it, or which none was found for, and ask the user. Leaves alone a
/// request decided, withdrawn or routed elsewhere meanwhile.
pub(super) fn hand_back(
    tx: &Write<'_>,
    key: &str,
    decider: Option<&SpaceId>,
) -> Result<FollowUps> {
    let Some(mut stored) = holding(tx, key, decider)? else {
        return Ok(FollowUps::default());
    };
    if stored.decider.take().is_some() {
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
