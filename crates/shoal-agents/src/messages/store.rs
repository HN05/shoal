//! The store side of a space's alerts.
use shoal_store::Write;
use std::path::PathBuf;

use anyhow::{Result, ensure};
use rusqlite::{Connection, params};

use super::{Delivery, Queued, RecordCopies};
use crate::daemon::Records;
use shoal_daemon_base::{
    alerts::{self, About, Alert, MAX_UNREAD, MAX_UNREAD_BYTES, NewAlert, Unread},
    notifications,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::MarkedAlert;

/// Queue `alert` for the agent of the space `space_id` in the caller's
/// transaction, with the records of the files it `copied`, `for_user` when
/// the user receives it should the space go before its agent reads it:
/// its ID, or that of an identical alert from the same sender about the
/// same space that is still unread, which it does not repeat. An identical
/// unread alert that does not wake the agent wakes it once queued again
/// with [`Delivery::Wake`]. A workspace being removed takes none, since
/// removal decides from the alerts it has. One that would leave more
/// unread than its agent receives at once fails, and the caller's
/// transaction rolls back what it recorded.
pub(crate) fn insert(
    tx: &Write<'_>,
    records: &dyn Records,
    space_id: &SpaceId,
    alert: &NewAlert,
    delivery: Delivery,
    for_user: bool,
    copied: Option<&RecordCopies>,
) -> Result<Queued> {
    records.ensure_takes_alerts(tx, space_id)?;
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
        wake_with(tx, id)?;
        return Ok(Queued { id, new: true });
    }
    ensure_room(tx, space_id)?;
    let id = alerts::insert(tx, Some(space_id), alert, wakes, for_user)?;
    ensure_fits(tx, space_id)?;
    Ok(Queued { id, new: true })
}

/// Have the unread alert `id` wake its agent.
fn wake_with(tx: &Write<'_>, id: i64) -> Result<()> {
    tx.execute("UPDATE alerts SET wakes=1 WHERE id=?1", [id])?;
    Ok(())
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
    // Names repeat: an alert names the space its ID names, and is the same
    // as another only when both name that space.
    let about = &alert.about;
    let candidates = tx
        .prepare(
            "SELECT id,wakes FROM alerts
                WHERE recipient_id=?1 AND read=0 AND message=?2
                    AND space IS ?3 AND space_id IS ?4 AND kind=?5 AND sender=?6
                    AND relayed_files=?7 ORDER BY id",
        )?
        .query_map(
            params![
                space_id,
                alert.message,
                about.name,
                about.id,
                alert.kind,
                alert.sender,
                alert.relayed_column()?
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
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
                WHERE a.recipient_id IS NOT NULL AND a.read=0
                    AND t.path IN (SELECT value FROM json_each(?1))",
        )?
        .query_map([serde_json::to_string(paths)?], |row| row.get(0))?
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

/// Whether an unread alert from the user waits for the agent of the space
/// `space_id`.
pub fn user_alert_unread(db: &Connection, space_id: &SpaceId) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM alerts
            WHERE recipient_id=?1 AND read=0 AND sender=?2)",
        params![space_id, alerts::Sender::User],
        |row| row.get(0),
    )?)
}

/// Every space's unread alerts, oldest first, as its agent reads them.
pub fn every_unread(db: &Connection) -> Result<Vec<Alert>> {
    alerts::select(
        db,
        "WHERE a.recipient_id IS NOT NULL AND a.read=0 ORDER BY a.seq",
        [],
    )
}

/// Mark `alert` of the space `space_id` read, which its agent received.
pub(crate) fn mark_delivered(tx: &Write<'_>, space_id: &SpaceId, alert: MarkedAlert) -> Result<()> {
    tx.execute(
        "UPDATE alerts SET read=1 WHERE id=?1 AND seq=?2 AND recipient_id=?3",
        params![alert.id, alert.seq, space_id],
    )?;
    Ok(())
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
    let unread = tx
        .prepare(
            "SELECT id,kind,sender,space,space_id,message,relayed_files FROM alerts
                WHERE recipient_id=?1 AND read=0 AND for_user=1 ORDER BY id",
        )?
        .query_map([space_id], |row| {
            let alert = NewAlert {
                kind: row.get("kind")?,
                sender: row.get("sender")?,
                about: About {
                    name: row.get("space")?,
                    id: row.get("space_id")?,
                    subject: None,
                },
                message: row.get("message")?,
                attachments: Vec::new(),
                relayed: shoal_store::json_column(row, "relayed_files")?.unwrap_or_default(),
            };
            Ok((row.get::<_, i64>("id")?, alert))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    unread
        .into_iter()
        .map(|(id, alert)| {
            Ok(NewAlert {
                attachments: alerts::attachments(tx, id)?,
                ..alert
            })
        })
        .collect()
}
