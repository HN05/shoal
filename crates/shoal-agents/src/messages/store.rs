//! The store side of a space's alerts.
use shoal_store::Write;
use std::path::PathBuf;

use anyhow::{Result, ensure};
use rusqlite::{Connection, params};

use super::{Delivery, Queued, RecordCopies, WakingUnread};
use crate::daemon::Records;
use shoal_daemon_base::{
    alerts::{self, Alert, AlertKind, MAX_UNREAD, MAX_UNREAD_BYTES, NewAlert, Sender, Unread},
    notifications,
};
use shoal_ids::space_ids::SpaceId;

/// Queue `alert` for the agent of the space `space_id` in the caller's
/// transaction, with the records of the files it `copied`, `for_user` when
/// the user receives it should the space go before its agent reads it:
/// its ID, or that of an identical alert from the same sender about the
/// same space that is still unread, which it does not repeat. An identical
/// unread alert that does not wake the agent wakes it once queued again
/// with [`Delivery::Wake`]. An alert that came by the same delivery from
/// another machine, read or not, stands for it while this machine keeps it.
/// A workspace being removed takes none, since removal decides from the
/// alerts it has. One that would leave more unread than its agent receives
/// at once fails, and the caller's transaction rolls back what it recorded.
pub(crate) fn insert(
    tx: &Write<'_>,
    records: &dyn Records,
    space_id: &SpaceId,
    alert: &NewAlert,
    delivery: Delivery,
    for_user: bool,
    copied: Option<&RecordCopies>,
) -> Result<Queued> {
    if let Some(id) = alerts::delivered(tx, alert)? {
        return Ok(Queued { id, new: false });
    }
    let queued = insert_new(tx, records, space_id, alert, delivery, for_user, copied)?;
    alerts::record_delivery(tx, alert, queued.id)?;
    Ok(queued)
}

/// Queue `alert` as [`insert`] does, for a delivery no alert stands for.
fn insert_new(
    tx: &Write<'_>,
    records: &dyn Records,
    space_id: &SpaceId,
    alert: &NewAlert,
    delivery: Delivery,
    for_user: bool,
    copied: Option<&RecordCopies>,
) -> Result<Queued> {
    records.spaces().ensure_takes_alerts(&tx.read(), space_id)?;
    let wakes = delivery == Delivery::Wake;
    let pending = identical_unread(tx, space_id, alert)?;
    if let Some(copied) = copied {
        // An identical alert's copies may take new titles.
        copied(tx, space_id)?;
        ensure_fits(tx, space_id)?;
    }
    if let Some((id, woke)) = pending {
        if woke || !wakes {
            return Ok(Queued { id, new: false });
        }
        alerts::mark_waking(tx, id)?;
        return Ok(Queued { id, new: true });
    }
    ensure_room(tx, space_id)?;
    let id = alerts::insert(tx, Some(space_id), alert, wakes, for_user)?;
    ensure_fits(tx, space_id)?;
    Ok(Queued { id, new: true })
}

/// Fail when the space `space_id` holds as many unread alerts as one may.
fn ensure_room(tx: &Connection, space_id: &SpaceId) -> Result<()> {
    let unread: i64 = tx.query_row(
        "SELECT COUNT(*) FROM alerts WHERE recipient_id=?1 AND read=0",
        [space_id],
        |row| row.get(0),
    )?;
    ensure!(
        unread < MAX_UNREAD,
        "the space already has {MAX_UNREAD} unread alerts"
    );
    Ok(())
}

/// The ID of an unread alert to the space `space_id` identical to `alert`,
/// with whether it wakes the agent.
fn identical_unread(
    tx: &Connection,
    space_id: &SpaceId,
    alert: &NewAlert,
) -> Result<Option<(i64, bool)>> {
    let candidates = (alerts::unread_of(tx, Some(space_id))?.into_iter())
        .filter(|kept| kept.says(alert))
        .map(|kept| (kept.id, kept.wakes))
        .collect();
    alerts::attaching_same(tx, alert, candidates)
}

/// Fail when a space whose unread alerts hold any of the files at `paths`,
/// as the caller's transaction just recorded them, would take more than its
/// agent receives at once, as when a new title lengthens a file.
pub fn ensure_holders_fit(db: &Connection, paths: &[PathBuf]) -> Result<()> {
    let holders = db
        .prepare(
            "SELECT DISTINCT a.recipient_id FROM alerts a
                JOIN alert_attachments t ON t.alert_id=a.id
                WHERE a.recipient_id<>?2 AND a.read=0
                    AND t.path IN (SELECT value FROM json_each(?1))",
        )?
        .query_map(
            params![serde_json::to_string(paths)?, SpaceId::ROOT],
            |row| row.get(0),
        )?
        .collect::<rusqlite::Result<Vec<SpaceId>>>()?;
    holders
        .iter()
        .try_for_each(|space_id| ensure_fits(db, space_id))
}

/// Fail when the unread alerts of the space `space_id` take more than its
/// agent receives at once.
fn ensure_fits(db: &Connection, space_id: &SpaceId) -> Result<()> {
    ensure!(
        delivered_bytes(db, space_id)? <= MAX_UNREAD_BYTES,
        "the space's unread alerts would exceed {MAX_UNREAD_BYTES} bytes"
    );
    Ok(())
}

/// The bytes the unread alerts of the space `space_id` take as its agent
/// receives them.
fn delivered_bytes(db: &Connection, space_id: &SpaceId) -> Result<usize> {
    Ok(serde_json::to_vec(&all_unread(db, space_id)?.alerts)?.len())
}

/// The unread alerts of the space `space_id` its agent reads next, oldest
/// first: as many as one delivery carries, leaving the rest unread for the
/// next, as alerts a migration kept beyond the limit may need.
pub(crate) fn unread(db: &Connection, space_id: &SpaceId) -> Result<Unread> {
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
fn all_unread(db: &Connection, space_id: &SpaceId) -> Result<Unread> {
    let alerts = alerts::select(
        db,
        "WHERE a.recipient_id=?1 AND a.read=0 ORDER BY a.seq",
        [space_id],
    )?;
    let wakes = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM alerts WHERE recipient_id=?1 AND read=0 AND wakes)",
        [space_id],
        |row| row.get(0),
    )?;
    Ok(Unread { alerts, wakes })
}

/// Which unread alerts that wake the agent of the space `space_id` wait
/// for it.
pub fn waking_unread(db: &Connection, space_id: &SpaceId) -> Result<WakingUnread> {
    let waking = alerts::select(
        db,
        "WHERE a.recipient_id=?1 AND a.read=0 AND a.wakes ORDER BY a.seq",
        [space_id],
    )?;
    Ok(if waking.iter().any(|alert| !answers_nothing(alert)) {
        WakingUnread::Alerts
    } else if waking.is_empty() {
        WakingUnread::Nothing
    } else {
        WakingUnread::Notices
    })
}

/// Whether `alert` is a notice of Shoal's that answers nothing: its
/// reminder that the agent stays idle, or the notice it leaves an agent it
/// stops because its own space is blocked. A space below's blocked notice
/// names that space.
fn answers_nothing(alert: &Alert) -> bool {
    let stopped_blocked = alert.kind == AlertKind::SpaceBlocked
        && alert.sender == Sender::Shoal
        && alert.space_id.is_none();
    stopped_blocked || alert.kind == AlertKind::IdleWake
}

/// Whether an unread alert that wakes the agent of the space `space_id`
/// waits for it from a party, the user or a space's agent, rather than
/// from Shoal.
pub fn party_alert_unread(db: &Connection, space_id: &SpaceId) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM alerts
            WHERE recipient_id=?1 AND read=0 AND wakes AND sender<>?2)",
        params![space_id, Sender::Shoal],
        |row| row.get(0),
    )?)
}

/// Every space's unread alerts, oldest first, as its agent reads them.
pub fn every_unread(db: &Connection) -> Result<Vec<Alert>> {
    alerts::select(
        db,
        "WHERE a.recipient_id<>?1 AND a.read=0 ORDER BY a.seq",
        [SpaceId::ROOT],
    )
}

/// Give the user the unread alerts of the space `space_id`, which is being
/// removed, that the user would have received without its agent, with the
/// files they attach, in the transaction that deletes the space and with it
/// the alerts. Returns the last alert recorded.
pub fn hand_to_user(tx: &Write<'_>, space_id: &SpaceId) -> Result<Option<i64>> {
    let mut last = None;
    for alert in for_user_unread(tx, space_id)? {
        let recorded = notifications::insert(tx, &alert)?;
        if recorded.new {
            last = Some(recorded.id);
        }
    }
    Ok(last)
}

/// The unread alerts of the space `space_id` that the user would have
/// received without its agent, oldest first, as the user's alerts.
fn for_user_unread(tx: &Connection, space_id: &SpaceId) -> Result<Vec<NewAlert>> {
    (alerts::unread_of(tx, Some(space_id))?.into_iter())
        .filter(|kept| kept.for_user)
        .map(|kept| {
            let id = kept.id;
            Ok(NewAlert {
                attachments: alerts::attachments(tx, id)?,
                ..kept.resent()
            })
        })
        .collect()
}
