use shoal_store::{Read, State, Write};
use std::path::PathBuf;

use anyhow::{Result, ensure};

use super::{Queued, RecordCopies, WakingUnread};
use crate::daemon::Records;
use shoal_daemon_base::{
    alerts::{
        self, Alert, AlertKind, MAX_UNREAD, MAX_UNREAD_BYTES, NewAlert, Received, Refused, Sender,
        Unread, sharing,
    },
    notifications::{self, gives_way},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::MarkedAlert;

/// An identical alert from the same sender about the same space that is still
/// unread is not repeated, but wakes the agent once queued again as one that
/// wakes. An alert that came by the same delivery from another machine, read or
/// not, stands for it while this machine keeps it. A refusal fails, and the
/// caller's transaction rolls back what it recorded.
pub(crate) fn insert(
    tx: &Write<'_>,
    records: &dyn Records,
    space_id: &SpaceId,
    alert: &NewAlert,
    for_user: bool,
    copied: Option<&RecordCopies>,
) -> Result<Queued> {
    Ok(offer(tx, records, space_id, alert, for_user, copied)??)
}

/// Refuses for a space being removed, since removal decides from the alerts it
/// has. A refusal records nothing but the copies `copied` recorded.
pub(crate) fn offer(
    tx: &Write<'_>,
    records: &dyn Records,
    space_id: &SpaceId,
    alert: &NewAlert,
    for_user: bool,
    copied: Option<&RecordCopies>,
) -> Result<Result<Queued, Refused>> {
    if let Some(id) = alerts::delivered(&tx.state(), alert) {
        return Ok(Ok(Queued { id, new: false }));
    }
    if let Some(id) = joined_already(&tx.state(), space_id, alert) {
        return Ok(Ok(Queued { id, new: false }));
    }
    let queued = insert_new(tx, records, space_id, alert, for_user, copied)?;
    if let Ok(queued) = &queued {
        alerts::record_delivery(tx, alert, queued.id);
    }
    Ok(queued)
}

fn joined_already(state: &State, space_id: &SpaceId, alert: &NewAlert) -> Option<i64> {
    let id = alerts::at_place(state, alert.joins?)?.id;
    alerts::received(state, id, Some(space_id)).map(|_| id)
}

fn insert_new(
    tx: &Write<'_>,
    records: &dyn Records,
    space_id: &SpaceId,
    alert: &NewAlert,
    for_user: bool,
    copied: Option<&RecordCopies>,
) -> Result<Result<Queued, Refused>> {
    if let Some(refused) = records.spaces().alert_refusal(&tx.state(), space_id) {
        return Ok(Err(refused));
    }
    let pending = identical_unread(&tx.state(), space_id, alert);
    if let Some(copied) = copied {
        // An identical alert's copies may take new titles.
        copied(tx, space_id)?;
        ensure_fits(&tx.read(), space_id)?;
    }
    if let (Some((earlier, _)), Some(place)) = (pending, alert.joins) {
        let id = sharing::join_instead(tx, earlier, space_id, alert, place, for_user)?;
        return Ok(Ok(Queued { id, new: true }));
    }
    if let Some((id, woke)) = pending {
        if woke || !alert.wakes {
            return Ok(Ok(Queued { id, new: false }));
        }
        alerts::mark_waking(tx, id, space_id);
        return Ok(Ok(Queued { id, new: true }));
    }
    match room_for(&tx.read(), space_id, alert)? {
        Ok(displaced) => alerts::delete_for(tx, Some(space_id), displaced),
        Err(refused) => return Ok(Err(refused)),
    };
    let id = alerts::insert(tx, Some(space_id), alert, for_user)?;
    Ok(Ok(Queued { id, new: true }))
}

fn room_for(
    db: &Read<'_>,
    space_id: &SpaceId,
    alert: &NewAlert,
) -> Result<Result<Vec<i64>, Refused>> {
    let mut unread = unread_in_order(db.state(), space_id);
    let mut displaced = Vec::new();
    while let Some(refused) = refusal_beside(db, &unread, space_id, alert)? {
        let Some(oldest) = unread.iter().position(gives_way) else {
            return Ok(Err(refused));
        };
        displaced.push(unread.remove(oldest).id);
    }
    Ok(Ok(displaced))
}

fn refusal_beside(
    db: &Read<'_>,
    unread: &[alerts::Received<'_>],
    space_id: &SpaceId,
    alert: &NewAlert,
) -> Result<Option<Refused>> {
    if unread.len() >= MAX_UNREAD {
        return Ok(Some(Refused::Full));
    }
    let mut shown = alerts::shown(db, unread.iter().copied())?;
    shown.push(alerts::shown_once_inserted(db.state(), space_id, alert));
    let bytes = serde_json::to_vec(&shown)?.len();
    Ok((bytes > MAX_UNREAD_BYTES).then_some(Refused::Oversized))
}

fn identical_unread(state: &State, space_id: &SpaceId, alert: &NewAlert) -> Option<(i64, bool)> {
    (alerts::unread_of(state, Some(space_id)).into_iter())
        .find(|kept| kept.says(alert) && kept.attachments() == alert.attachments)
        .map(|kept| (kept.id, kept.wakes))
}

/// A new title may lengthen a file an unread alert names.
pub fn ensure_holders_fit(db: &Read<'_>, paths: &[PathBuf]) -> Result<()> {
    let holding = (alerts::every(db.state()).into_iter())
        .filter(|kept| !kept.read && kept.attachments().iter().any(|path| paths.contains(path)));
    let holders: std::collections::BTreeSet<&SpaceId> =
        holding.filter_map(|kept| kept.recipient()).collect();
    holders
        .into_iter()
        .try_for_each(|space_id| ensure_fits(db, space_id))
}

fn ensure_fits(db: &Read<'_>, space_id: &SpaceId) -> Result<()> {
    ensure!(
        delivered_bytes(db, space_id)? <= MAX_UNREAD_BYTES,
        Refused::Oversized
    );
    Ok(())
}

fn delivered_bytes(db: &Read<'_>, space_id: &SpaceId) -> Result<usize> {
    let mut unread = unread_in_order(db.state(), space_id);
    unread.retain(|kept| !gives_way(kept));
    Ok(serde_json::to_vec(&alerts::shown(db, unread)?)?.len())
}

/// Leaves the rest unread for the next delivery, as alerts a migration kept
/// beyond the limit may need.
pub(crate) fn unread(db: &Read<'_>, space_id: &SpaceId) -> Result<Unread> {
    let mut unread = all_unread(db, space_id)?;
    unread.alerts = one_delivery(unread.alerts)?;
    Ok(unread)
}

fn one_delivery(mut alerts: Vec<Alert>) -> Result<Vec<Alert>> {
    let mut bytes = 1;
    for (taken, alert) in alerts.iter().enumerate() {
        bytes += serde_json::to_vec(alert)?.len() + 1;
        if bytes > MAX_UNREAD_BYTES && taken > 0 {
            alerts.truncate(taken);
            break;
        }
    }
    Ok(alerts)
}

fn all_unread(db: &Read<'_>, space_id: &SpaceId) -> Result<Unread> {
    let unread = unread_in_order(db.state(), space_id);
    let wakes = unread.iter().any(|kept| kept.wakes);
    let alerts = alerts::shown(db, unread)?;
    Ok(Unread { alerts, wakes })
}

fn unread_in_order<'s>(state: &'s State, space_id: &SpaceId) -> Vec<Received<'s>> {
    let kept = alerts::of_recipient(state, Some(space_id)).into_iter();
    kept.filter(|kept| !kept.read).collect()
}

pub fn waking_unread(state: &State, space_id: &SpaceId) -> WakingUnread {
    let waking: Vec<Received<'_>> = (unread_in_order(state, space_id).into_iter())
        .filter(|kept| kept.wakes)
        .collect();
    if waking.iter().any(|kept| !answers_nothing(kept)) {
        WakingUnread::Alerts
    } else if waking.is_empty() {
        WakingUnread::Nothing
    } else {
        WakingUnread::Notices
    }
}

pub(crate) fn wake_for_sent(tx: &Write<'_>, space_id: &SpaceId) {
    let sent: Vec<i64> = (unread_in_order(&tx.state(), space_id).into_iter())
        .filter(|kept| !kept.wakes && kept.sender != Sender::Shoal)
        .map(|kept| kept.id)
        .collect();
    for id in sent {
        alerts::mark_waking(tx, id, space_id);
    }
}

/// It makes the agent's restore the user's own.
pub fn user_alert_unread(state: &State, space_id: &SpaceId) -> bool {
    (unread_in_order(state, space_id).into_iter())
        .any(|kept| kept.wakes && kept.sender == Sender::User)
}

/// A space below's blocked notice names that space.
fn answers_nothing(alert: &alerts::Kept) -> bool {
    let stopped_blocked = alert.kind() == AlertKind::SpaceBlocked
        && alert.sender == Sender::Shoal
        && alert.space_id.is_none();
    stopped_blocked || alert.kind() == AlertKind::IdleWake
}

pub fn party_alert_unread(state: &State, space_id: &SpaceId) -> bool {
    let unread = alerts::unread_of(state, Some(space_id));
    (unread.iter()).any(|kept| kept.wakes && kept.sender != Sender::Shoal)
}

pub fn agent_alert_unread(state: &State, space_id: &SpaceId) -> bool {
    let unread = alerts::unread_of(state, Some(space_id));
    (unread.iter()).any(|kept| kept.wakes && kept.sender == Sender::Space)
}

pub fn every_unread(db: &Read<'_>) -> Result<Vec<Alert>> {
    let every = alerts::every(db.state()).into_iter();
    let unread = every.filter(|kept| !kept.read && kept.recipient().is_some());
    alerts::shown(db, unread)
}

/// Runs in the transaction that deletes the space. Each original is marked
/// read, so a restore of the space does not deliver it again.
pub fn hand_to_user(tx: &Write<'_>, space_id: &SpaceId) -> Result<Option<i64>> {
    let mut last = None;
    for kept in for_user_unread(&tx.state(), space_id) {
        let recorded = notifications::insert(tx, &kept.resent())?;
        let original = MarkedAlert {
            id: kept.id,
            seq: kept.seq,
        };
        alerts::mark_read(tx, Some(space_id), original);
        if recorded.new {
            last = Some(recorded.id);
        }
    }
    Ok(last)
}

fn for_user_unread<'s>(state: &'s State, space_id: &SpaceId) -> Vec<Received<'s>> {
    let unread = alerts::of_recipient(state, Some(space_id)).into_iter();
    let for_user = unread.filter(|kept| !kept.read && kept.for_user);
    for_user.collect()
}
