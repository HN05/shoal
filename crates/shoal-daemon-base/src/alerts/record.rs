//! What an alert's row keeps beside the columns its queries find it by,
//! and the unread alerts of one recipient as decisions over them read
//! them.
use anyhow::Result;
use rusqlite::{Connection, Row};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::{AlertKind, Sender};
use shoal_protocol::space_names::SpaceName;
use shoal_store::Write;
use shoal_store::records::Json;

use super::relayed::{self, StoredFile};
use super::{About, NewAlert};

shoal_store::stored_record! {
    /// What an alert says and what it names, beside its recipient, sender
    /// and marks.
    pub(super) AlertRecord(StoredAlert) in alerts.record;
    schema = crate::SCHEMA;
    samples = tests::alerts();
}

/// What an alert's row keeps in its record: its kind, the name of the
/// space it names, the key of the request it asks about, its text and the
/// records of its files another machine keeps.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredAlert {
    pub(super) kind: AlertKind,
    #[serde(default)]
    pub(super) space: Option<SpaceName>,
    #[serde(default)]
    pub(super) subject: Option<String>,
    pub(super) message: String,
    #[serde(default)]
    pub(super) relayed_files: Vec<StoredFile>,
}

impl StoredAlert {
    /// The record of `alert`.
    pub(super) fn of(alert: &NewAlert) -> Json<AlertRecord> {
        Json::new(Self {
            kind: alert.kind,
            space: alert.about.name.clone(),
            subject: alert.about.subject.clone(),
            message: alert.message.clone(),
            relayed_files: relayed::stored(&alert.relayed),
        })
    }
}

/// The record column of `row`.
pub(super) fn read(row: &Row<'_>) -> rusqlite::Result<StoredAlert> {
    Ok(row.get::<_, Json<AlertRecord>>("record")?.into_inner())
}

/// An unread alert as its row keeps it.
#[derive(Debug, Clone)]
pub struct Kept {
    pub id: i64,
    pub sender: Sender,
    pub space_id: Option<SpaceId>,
    pub wakes: bool,
    /// Whether the user receives it should its space go before its agent
    /// reads it.
    pub for_user: bool,
    record: StoredAlert,
}

impl Kept {
    /// Whether it says what `alert` says, from the same sender about the
    /// same space, whatever request each asks about. Names repeat: an alert
    /// names the space its ID names, and is the same as another only when
    /// both name that space.
    pub fn says(&self, alert: &NewAlert) -> bool {
        self.sender == alert.sender
            && self.space_id == alert.about.id
            && self.record.space == alert.about.name
            && self.record.kind == alert.kind
            && self.record.message == alert.message
            && relayed::sent(&self.record.relayed_files) == alert.relayed
    }

    pub fn kind(&self) -> AlertKind {
        self.record.kind
    }

    pub fn message(&self) -> &str {
        &self.record.message
    }

    /// The key of the request it asks about.
    pub fn subject(&self) -> Option<&str> {
        self.record.subject.as_deref()
    }

    /// The alert to record again for another recipient, without the copies
    /// this machine keeps of its files, which [`super::attachments`] reads.
    pub fn resent(self) -> NewAlert {
        NewAlert {
            kind: self.record.kind,
            sender: self.sender,
            about: About {
                name: self.record.space,
                id: self.space_id,
                subject: None,
            },
            message: self.record.message,
            attachments: Vec::new(),
            relayed: relayed::sent(&self.record.relayed_files),
            delivery: None,
        }
    }
}

/// The unread alerts of the space `recipient`, or of the user without
/// one, in the order of their IDs.
pub fn unread_of(db: &Connection, recipient: Option<&SpaceId>) -> Result<Vec<Kept>> {
    let mut statement = db.prepare_cached(
        "SELECT id,sender,space_id,wakes,for_user,record FROM alerts
            WHERE recipient_id=?1 AND read=0 ORDER BY id",
    )?;
    let kept = statement.query_map([SpaceId::or_root(recipient)], |row| {
        Ok(Kept {
            id: row.get("id")?,
            sender: row.get("sender")?,
            space_id: row.get("space_id")?,
            wakes: row.get("wakes")?,
            for_user: row.get("for_user")?,
            record: read(row)?,
        })
    })?;
    Ok(kept.collect::<rusqlite::Result<_>>()?)
}

/// Delete the alerts `ids`; whether there were any.
pub fn delete(tx: &Write<'_>, ids: impl IntoIterator<Item = i64>) -> Result<bool> {
    let mut statement = tx.prepare_cached("DELETE FROM alerts WHERE id=?1")?;
    let mut deleted = 0;
    for id in ids {
        deleted += statement.execute([id])?;
    }
    Ok(deleted > 0)
}

#[cfg(test)]
mod tests;
