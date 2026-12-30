//! The store side of a space's alerts.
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

/// Queue `alert` for the agent of the space `space_id` in the caller's
/// transaction, with the records of the files it `copied`, `for_user` when
/// the user receives it should the space go before its agent reads it:
/// its ID, or that of an identical alert from the same sender about the
/// same space that is still unread, which it does not repeat. An identical
/// unread alert that does not wake the agent wakes it once queued again
/// as one that wakes. An alert that came by the same delivery from
/// another machine, read or not, stands for it while this machine keeps it.
/// An alert to a set of spaces takes the place of an identical unread one
/// instead, so that every member has it under one number.
/// A refusal fails, and the caller's transaction rolls back what it
/// recorded.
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

/// Queue `alert` as [`insert`] does, or say why the space refuses it: it
/// is gone or being removed, since removal decides from the alerts it has,
/// or a new unread alert would leave more than its agent receives at once,
/// even once the machine's unread news gives way.
/// A refusal records nothing but the copies `copied` recorded.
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

/// The number of the alert that `alert` joins, once the space `space_id`
/// receives it.
fn joined_already(state: &State, space_id: &SpaceId, alert: &NewAlert) -> Option<i64> {
    let id = alerts::at_place(state, alert.joins?)?.id;
    alerts::received(state, id, Some(space_id)).map(|_| id)
}

/// Queue `alert` as [`offer`] does, for a delivery no alert stands for.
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

/// The unread news of this machine, the oldest, that gives way to a new
/// unread `alert` for the space `space_id`, or why the space takes none even
/// then.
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

/// Why the space `space_id` takes no new `alert` beside `unread`: they are as
/// many as one may hold, or would take more than its agent receives at once.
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

/// The ID of an unread alert to the space `space_id` identical to `alert`,
/// with whether it wakes the agent.
fn identical_unread(state: &State, space_id: &SpaceId, alert: &NewAlert) -> Option<(i64, bool)> {
    (alerts::unread_of(state, Some(space_id)).into_iter())
        .find(|kept| kept.says(alert) && kept.attachments() == alert.attachments)
        .map(|kept| (kept.id, kept.wakes))
}

/// Fail when a space whose unread alerts hold any of the files at `paths`,
/// as the caller's transaction just recorded them, would take more than its
/// agent receives at once, as when a new title lengthens a file.
pub fn ensure_holders_fit(db: &Read<'_>, paths: &[PathBuf]) -> Result<()> {
    let holding = (alerts::every(db.state()).into_iter())
        .filter(|kept| !kept.read && kept.attachments().iter().any(|path| paths.contains(path)));
    let holders: std::collections::BTreeSet<&SpaceId> =
        holding.filter_map(|kept| kept.recipient()).collect();
    holders
        .into_iter()
        .try_for_each(|space_id| ensure_fits(db, space_id))
}

/// Fail when the unread alerts of the space `space_id`, without the news that
/// gives way, take more than its agent receives at once.
fn ensure_fits(db: &Read<'_>, space_id: &SpaceId) -> Result<()> {
    ensure!(
        delivered_bytes(db, space_id)? <= MAX_UNREAD_BYTES,
        Refused::Oversized
    );
    Ok(())
}

/// The bytes the unread alerts of the space `space_id`, without the news that
/// gives way, take as its agent receives them.
fn delivered_bytes(db: &Read<'_>, space_id: &SpaceId) -> Result<usize> {
    let mut unread = unread_in_order(db.state(), space_id);
    unread.retain(|kept| !gives_way(kept));
    Ok(serde_json::to_vec(&alerts::shown(db, unread)?)?.len())
}

/// The unread alerts of the space `space_id` its agent reads next, oldest
/// first: as many as one delivery carries, leaving the rest unread for the
/// next, as alerts a migration kept beyond the limit may need.
pub(crate) fn unread(db: &Read<'_>, space_id: &SpaceId) -> Result<Unread> {
    let mut unread = all_unread(db, space_id)?;
    unread.alerts = one_delivery(unread.alerts)?;
    Ok(unread)
}

/// The leading `alerts` that take at most [`MAX_UNREAD_BYTES`] as an agent
/// receives them, and at least the first.
fn one_delivery(mut alerts: Vec<Alert>) -> Result<Vec<Alert>> {
    // A list's brackets and the commas between its alerts.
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

/// Every unread alert of the space `space_id`, oldest first, and whether
/// one of them wakes its agent.
fn all_unread(db: &Read<'_>, space_id: &SpaceId) -> Result<Unread> {
    let unread = unread_in_order(db.state(), space_id);
    let wakes = unread.iter().any(|kept| kept.wakes);
    let alerts = alerts::shown(db, unread)?;
    Ok(Unread { alerts, wakes })
}

/// The unread alerts of the space `space_id`, oldest first.
fn unread_in_order<'s>(state: &'s State, space_id: &SpaceId) -> Vec<Received<'s>> {
    let kept = alerts::of_recipient(state, Some(space_id)).into_iter();
    kept.filter(|kept| !kept.read).collect()
}

/// Which unread alerts that wake the agent of the space `space_id` wait
/// for it.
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

/// Have the unread alerts that the user or another agent sent the agent of
/// the space `space_id` wake it. Shoal's own keep whether they do.
pub(crate) fn wake_for_sent(tx: &Write<'_>, space_id: &SpaceId) {
    let sent: Vec<i64> = (unread_in_order(&tx.state(), space_id).into_iter())
        .filter(|kept| !kept.wakes && kept.sender != Sender::Shoal)
        .map(|kept| kept.id)
        .collect();
    for id in sent {
        alerts::mark_waking(tx, id, space_id);
    }
}

/// Whether an unread alert the user sent waits to wake the agent of the
/// space `space_id`, which makes its restore the user's own.
pub fn user_alert_unread(state: &State, space_id: &SpaceId) -> bool {
    (unread_in_order(state, space_id).into_iter())
        .any(|kept| kept.wakes && kept.sender == Sender::User)
}

/// Whether `alert` is a notice of Shoal's that answers nothing: its
/// reminder that the agent stays idle, or the notice it leaves an agent it
/// stops because its own space is blocked. A space below's blocked notice
/// names that space.
fn answers_nothing(alert: &alerts::Kept) -> bool {
    let stopped_blocked = alert.kind() == AlertKind::SpaceBlocked
        && alert.sender == Sender::Shoal
        && alert.space_id.is_none();
    stopped_blocked || alert.kind() == AlertKind::IdleWake
}

/// Whether an unread alert that wakes the agent of the space `space_id`
/// waits for it from a party, the user or a space's agent, rather than
/// from Shoal.
pub fn party_alert_unread(state: &State, space_id: &SpaceId) -> bool {
    let unread = alerts::unread_of(state, Some(space_id));
    (unread.iter()).any(|kept| kept.wakes && kept.sender != Sender::Shoal)
}

/// Whether an unread alert from another space's agent waits to wake the
/// agent of the space `space_id`.
pub fn agent_alert_unread(state: &State, space_id: &SpaceId) -> bool {
    let unread = alerts::unread_of(state, Some(space_id));
    (unread.iter()).any(|kept| kept.wakes && kept.sender == Sender::Space)
}

/// Every space's unread alerts, oldest first, as its agent reads them.
pub fn every_unread(db: &Read<'_>) -> Result<Vec<Alert>> {
    let every = alerts::every(db.state()).into_iter();
    let unread = every.filter(|kept| !kept.read && kept.recipient().is_some());
    alerts::shown(db, unread)
}

/// Give the user the unread alerts of the space `space_id`, which is being
/// removed, that the user would have received without its agent, with the
/// files they attach, in the transaction that deletes the space. Each
/// original is marked read, so a restore of the space does not deliver it
/// again. Returns the last alert recorded.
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

/// The unread alerts of the space `space_id` that the user would have
/// received without its agent, oldest first.
fn for_user_unread<'s>(state: &'s State, space_id: &SpaceId) -> Vec<Received<'s>> {
    let unread = alerts::of_recipient(state, Some(space_id)).into_iter();
    let for_user = unread.filter(|kept| !kept.read && kept.for_user);
    for_user.collect()
}
