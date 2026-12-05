//! The alert record, for the user (see [`crate::notifications`]) or for a
//! space's agent. Files attached to an alert are Shoal's copies, which
//! their space's attached files keep.
use shoal_store::Write;
use std::path::{Path, PathBuf};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, Params, params};
use shoal_ids::{delivery_ids::DeliveryId, space_ids::SpaceId};
use shoal_protocol::alerts::MarkedAlert;
pub use shoal_protocol::alerts::{Alert, AlertKind, Recipient, Sender, Sent};
use shoal_protocol::files::SentFile;

use shoal_protocol::space_names::SpaceName;

mod marks;
pub mod numbering;
mod places;
mod record;
mod relayed;
mod retraction;

pub use marks::{mark_in_chat, mark_read, mark_read_in_chat, mark_waking};
pub use record::{Kept, delete, unread_of};
pub use retraction::{retract_unread, retract_unread_about};

/// A space's unread alerts.
#[derive(Debug, Default)]
pub struct Unread {
    pub alerts: Vec<Alert>,
    /// Whether one of them starts an idle agent's next turn.
    pub wakes: bool,
}

/// Unread alerts one space may hold, and the bytes they may take as its
/// agent receives them, which leaves room in one response for the item
/// activity and leftovers delivered with them.
pub const MAX_UNREAD: i64 = 50;
pub const MAX_UNREAD_BYTES: usize = 40 * 1024;

/// Read alerts kept before older ones are pruned; unread ones stay.
pub const RETAINED: usize = 500;

/// The space an alert names: the one that sent it, or else the one it is
/// about, by its name at the time and its identity, which withdrawal
/// matches since names change and are reused; and the key of a request it
/// asks the user to decide.
#[derive(Debug, Clone, Default)]
pub struct About {
    pub name: Option<SpaceName>,
    pub id: Option<SpaceId>,
    pub subject: Option<String>,
}

impl About {
    /// A space named `name` whose identity the caller does not know, such
    /// as a launch that opened no workspace; names repeat, so it has none.
    pub fn named(name: Option<&SpaceName>) -> Self {
        Self {
            name: name.cloned(),
            ..Self::default()
        }
    }

    /// The space `id`, which has `name`.
    pub fn space(name: &SpaceName, id: &SpaceId) -> Self {
        Self {
            name: Some(name.clone()),
            id: Some(id.to_owned()),
            subject: None,
        }
    }
}

/// An alert to record: its kind, who sends it, what it names, its text and
/// Shoal's copies of the files attached to it: those this machine keeps, by
/// path, and the records of those another machine keeps, which relayed it.
#[derive(Debug, Clone)]
pub struct NewAlert {
    pub kind: AlertKind,
    pub sender: Sender,
    pub about: About,
    pub message: String,
    pub attachments: Vec<PathBuf>,
    pub relayed: Vec<SentFile>,
    /// The delivery from another machine it stands for, which queues it
    /// once however often that machine sends it.
    pub delivery: Option<DeliveryId>,
}

impl NewAlert {
    /// Shoal's alert of `kind` about `about`, without files.
    pub fn shoal(kind: AlertKind, about: About, message: String) -> Self {
        Self {
            kind,
            sender: Sender::Shoal,
            about,
            message,
            attachments: Vec::new(),
            relayed: Vec::new(),
            delivery: None,
        }
    }

    /// The alert with `files` attached: by path those this machine keeps,
    /// and by record those another machine keeps.
    pub fn with_files(self, files: &[SentFile]) -> Self {
        let relayed = files.iter().filter(|file| file.path().is_none());
        Self {
            attachments: shoal_protocol::files::paths_here(files),
            relayed: relayed.cloned().collect(),
            ..self
        }
    }
}

/// The columns [`row`] reads, of `alerts a` joined with the spaces it is
/// for (`r`) and names (`s`) as [`FROM`] joins them.
const COLUMNS: &str = "a.id,a.seq,a.created_at,a.sender,a.recipient_id,
    r.number AS recipient_number,r.record AS recipient_record,a.space_id,
    s.number AS number,a.read,a.record";

/// The alerts [`COLUMNS`] reads from.
const FROM: &str = "alerts a LEFT JOIN spaces r ON r.id=a.recipient_id
    LEFT JOIN spaces s ON s.id=a.space_id";

/// The alerts that `clauses`, such as a `WHERE` and an `ORDER BY` over
/// `alerts a`, select with `params`, each with its files.
pub fn select(db: &Connection, clauses: &str, params: impl Params) -> Result<Vec<Alert>> {
    let mut statement = db.prepare(&format!("SELECT {COLUMNS} FROM {FROM} {clauses}"))?;
    let alerts = statement
        .query_map(params, row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    alerts
        .into_iter()
        .map(|alert| with_kept_files(db, alert))
        .collect()
}

/// The alert a row of [`COLUMNS`] holds, with only the files another
/// machine keeps, which [`with_kept_files`] completes.
fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Alert> {
    let recipient = match (
        row.get::<_, SpaceId>("recipient_id")?.unless_root(),
        row.get("recipient_number")?,
        shoal_store::space_records::name_if_any(row, "recipient_record")?,
    ) {
        (Some(id), Some(number), Some(name)) => Some(Recipient { number, id, name }),
        _ => None,
    };
    let record = record::read(row)?;
    Ok(Alert {
        id: row.get("id")?,
        seq: row.get("seq")?,
        created_at: row.get("created_at")?,
        kind: record.kind,
        sender: row.get("sender")?,
        recipient,
        space: record.space,
        space_id: row.get("space_id")?,
        number: row.get("number")?,
        message: record.message,
        read: row.get("read")?,
        files: relayed::sent(&record.relayed_files),
        machine: None,
    })
}

/// `alert` with the files this machine keeps before those another machine
/// keeps.
fn with_kept_files(db: &Connection, mut alert: Alert) -> Result<Alert> {
    let kept = kept_files(db, alert.id)?;
    alert.files.splice(0..0, kept);
    Ok(alert)
}

/// The records of the files this machine keeps that the alert `id`
/// attaches, in its order. A copy whose record is gone is left out.
fn kept_files(db: &Connection, id: i64) -> Result<Vec<SentFile>> {
    let mut statement = db.prepare_cached(
        "SELECT f.id,f.space_id,f.path,f.record
            FROM alert_attachments t JOIN space_files f ON f.path=t.path
            WHERE t.alert_id=?1 ORDER BY t.position",
    )?;
    let files = statement.query_map([id], shoal_store::space_files::sent_file)?;
    Ok(files.collect::<rusqlite::Result<_>>()?)
}

/// The paths of Shoal's copies the alert `id` attaches, in its order.
pub fn attachments(db: &Connection, id: i64) -> Result<Vec<PathBuf>> {
    let mut statement = db
        .prepare_cached("SELECT path FROM alert_attachments WHERE alert_id=?1 ORDER BY position")?;
    let paths = statement.query_map([id], |row| row.get::<_, String>(0))?;
    Ok(paths
        .map(|path| path.map(PathBuf::from))
        .collect::<rusqlite::Result<_>>()?)
}

/// The first of `candidates`, by its alert's ID, whose alert attaches the
/// same copies as `alert`.
pub fn attaching_same<T>(
    db: &Connection,
    alert: &NewAlert,
    candidates: Vec<(i64, T)>,
) -> Result<Option<(i64, T)>> {
    for (id, value) in candidates {
        if attachments(db, id)? == alert.attachments {
            return Ok(Some((id, value)));
        }
    }
    Ok(None)
}

/// Record `alert` for the space `recipient`, or for the user, space 0,
/// without one, in the caller's transaction, under the next number of the
/// hub's sequence while this machine takes part in one, and prune the
/// oldest read alerts beyond those kept. Returns its ID.
pub fn insert(
    tx: &Write<'_>,
    recipient: Option<&SpaceId>,
    alert: &NewAlert,
    wakes: bool,
    for_user: bool,
) -> Result<i64> {
    let number = numbering::next(tx)?;
    let id = insert_row(tx, number, recipient, alert, wakes, for_user)?;
    attach(tx, id, &alert.attachments)?;
    prune_read(tx)?;
    Ok(id)
}

/// Write the row of `alert` for `recipient`, numbered `number`, or by the
/// table's own sequence without one, at the next place. Returns its ID.
fn insert_row(
    tx: &Write<'_>,
    number: Option<i64>,
    recipient: Option<&SpaceId>,
    alert: &NewAlert,
    wakes: bool,
    for_user: bool,
) -> Result<i64> {
    tx.execute(
        "INSERT INTO alerts(id,seq,created_at,sender,recipient_id,space_id,wakes,for_user,record)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![
            number,
            places::next(tx)?,
            crate::time::UnixTime::now(),
            alert.sender,
            SpaceId::or_root(recipient),
            alert.about.id,
            wakes,
            for_user,
            record::StoredAlert::of(alert),
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

/// Delete the oldest read alerts beyond the [`RETAINED`] newest.
fn prune_read(tx: &Write<'_>) -> Result<()> {
    tx.execute(
        "DELETE FROM alerts WHERE read=1
            AND seq <= (SELECT seq FROM alerts ORDER BY seq DESC LIMIT 1 OFFSET ?1)",
        [RETAINED as i64],
    )?;
    Ok(())
}

/// Record that the alert `id` attaches the copies at `paths`, in order.
fn attach(tx: &Write<'_>, id: i64, paths: &[PathBuf]) -> Result<()> {
    let mut statement = tx.prepare_cached(
        "INSERT INTO alert_attachments(alert_id,position,path) VALUES (?1,?2,?3)",
    )?;
    for (position, path) in (0_i64..).zip(paths) {
        statement.execute(params![id, position, path.to_string_lossy()])?;
    }
    Ok(())
}

/// The alert that stands for the delivery `alert` comes by, while this
/// machine keeps it.
pub fn delivered(db: &Connection, alert: &NewAlert) -> Result<Option<i64>> {
    let Some(delivery) = &alert.delivery else {
        return Ok(None);
    };
    let id = db
        .query_row(
            "SELECT alert_id FROM alert_deliveries WHERE delivery=?1",
            [delivery],
            |row| row.get(0),
        )
        .optional()?;
    Ok(id)
}

/// Record that the alert `id` stands for the delivery `alert` comes by, if
/// it comes by one, as an identical unread alert stands for a new one.
pub fn record_delivery(tx: &Write<'_>, alert: &NewAlert, id: i64) -> Result<()> {
    if let Some(delivery) = &alert.delivery {
        tx.execute(
            "INSERT INTO alert_deliveries(delivery,alert_id) VALUES (?1,?2)",
            params![delivery, id],
        )?;
    }
    Ok(())
}

/// Whether this machine keeps the alert `id`.
pub fn exists(db: &Connection, id: i64) -> Result<bool> {
    shoal_store::exists(db, "SELECT 1 FROM alerts WHERE id=?1", [id])
}

/// The alert `id` this machine keeps, as a request names it.
pub fn marked(db: &Connection, id: i64) -> Result<MarkedAlert> {
    let seq = db.query_row("SELECT seq FROM alerts WHERE id=?1", [id], |row| row.get(0))?;
    Ok(MarkedAlert { id, seq })
}

/// Whether this machine keeps the alert `id` unread, as the one alert that
/// holds the number.
pub fn unread(db: &Connection, id: i64) -> Result<bool> {
    shoal_store::exists(db, "SELECT 1 FROM alerts WHERE id=?1 AND read=0", [id])
}

/// Point the attached paths of every alert from `source` to
/// `destination`, in the transaction that moves a repository's directory
/// there. Any alert may hold the files a space of that repository sent,
/// such as one to a chat of another repository.
pub fn rebase_attachments(tx: &Write<'_>, source: &Path, destination: &Path) -> Result<()> {
    let attached: Vec<(i64, i64, String)> = tx
        .prepare("SELECT alert_id,position,path FROM alert_attachments")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, position, path) in attached {
        if let Ok(inside) = Path::new(&path).strip_prefix(source) {
            tx.execute(
                "UPDATE alert_attachments SET path=?3 WHERE alert_id=?1 AND position=?2",
                params![id, position, destination.join(inside).to_string_lossy()],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
