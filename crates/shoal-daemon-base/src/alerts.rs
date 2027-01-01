use shoal_store::{Read, State, Write};
use std::borrow::Cow;
use std::path::{Path, PathBuf};

use crate::conditions::Ongoing;
use anyhow::{Context as _, Result, ensure};
use shoal_ids::delivery_ids::DeliveryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::AlertRecipient;
use shoal_protocol::alerts::MarkedAlert;
pub use shoal_protocol::alerts::{Alert, AlertKind, Recipient, Sender, Sent};
use shoal_protocol::files::SentFile;
use shoal_protocol::references::Mention;
use shoal_protocol::space_names::SpaceName;

pub(crate) mod deliveries;
mod marks;
pub mod numbering;
pub(crate) mod places;
pub(crate) mod receipts;
pub(crate) mod record;
mod relayed;
pub mod reporting;
mod retraction;
pub mod sharing;
pub(crate) mod withdrawn_copies;

pub use marks::{mark_in_chat, mark_read, mark_read_in_chat, mark_waking};
pub use receipts::{
    Received, delete_for, every, forget_space, of_recipient, receipts, received, unread, unread_of,
};
pub use record::{Kept, at_place, get, records};
pub use retraction::{kept_unread, retract_unread, retract_unread_about, retract_unread_of};

pub fn space_dependents<D: shoal_store::watches::SpaceDependents>() -> shoal_store::watches::Interest
{
    shoal_store::watches::Interest::space_dependents::<receipts::ReceiptKind, D>()
}

#[derive(Debug, Default)]
pub struct Unread {
    pub alerts: Vec<Alert>,
    pub wakes: bool,
}

/// Leaves room in one response for the item activity and leftovers delivered
/// with the alerts.
pub const MAX_UNREAD: usize = 50;
pub const MAX_UNREAD_BYTES: usize = 40 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    Absent(SpaceId),
    Removing,
    Full,
    Oversized,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Absent(id) => write!(f, "no space {id}"),
            Self::Removing => f.write_str("the workspace is being removed"),
            Self::Full => write!(f, "the space already has {MAX_UNREAD} unread alerts"),
            Self::Oversized => write!(
                f,
                "the space's unread alerts would exceed {MAX_UNREAD_BYTES} bytes"
            ),
        }
    }
}

impl std::error::Error for Refused {}

pub const KEPT_READ_ALERTS: usize = 500;

#[derive(Debug, Clone, Default)]
pub struct About {
    pub name: Option<SpaceName>,
    pub id: Option<SpaceId>,
    pub subject: Option<String>,
}

impl About {
    pub fn named(name: Option<&SpaceName>) -> Self {
        Self {
            name: name.cloned(),
            ..Self::default()
        }
    }

    pub fn space(name: &SpaceName, id: &SpaceId) -> Self {
        Self {
            name: Some(name.clone()),
            id: Some(id.to_owned()),
            subject: None,
        }
    }
}

/// A CI job's step may run a fork's code, so Shoal alone reports on such work.
pub fn ensure_tells(state: &State, space: &SpaceId) -> Result<()> {
    ensure!(
        !shoal_store::tree::is_machine_work(state, space),
        "the machine's own work holds no permission to notify anyone; Shoal reports how it ends"
    );
    Ok(())
}

#[derive(Debug, Clone)]
pub struct NewAlert {
    pub kind: AlertKind,
    pub sender: Sender,
    pub about: About,
    pub message: String,
    pub references: Vec<Mention>,
    pub attachments: Vec<PathBuf>,
    pub relayed: Vec<SentFile>,
    pub delivery: Option<DeliveryId>,
    pub joins: Option<i64>,
    pub wakes: bool,
    pub ongoing: Option<Ongoing>,
    pub also_of: Option<SpaceId>,
    pub owner_step: Option<String>,
}

impl NewAlert {
    pub fn whole_message(&self) -> String {
        shoal_protocol::references::rendered_mentions(&self.message, &self.references)
    }

    pub fn shoal(kind: AlertKind, about: About, message: String) -> Self {
        Self {
            wakes: kind.wakes(),
            kind,
            sender: Sender::Shoal,
            about,
            message,
            references: Vec::new(),
            attachments: Vec::new(),
            relayed: Vec::new(),
            delivery: None,
            ongoing: None,
            also_of: None,
            owner_step: None,
            joins: None,
        }
    }

    pub fn for_owner(self, step: impl Into<String>) -> Self {
        Self {
            owner_step: Some(step.into()),
            ..self
        }
    }

    pub fn owners_copy(&self) -> Cow<'_, Self> {
        let Some(step) = &self.owner_step else {
            return Cow::Borrowed(self);
        };
        let end = if self.message.ends_with('.') { "" } else { "." };
        Cow::Owned(Self {
            message: format!("{}{end} {step}", self.message),
            owner_step: None,
            ..self.clone()
        })
    }

    pub fn while_ongoing(self, ongoing: Ongoing) -> Self {
        Self {
            ongoing: Some(ongoing),
            ..self
        }
    }

    pub fn also_of(self, space: SpaceId) -> Self {
        Self {
            also_of: Some(space),
            ..self
        }
    }

    pub fn waking(self, wakes: bool) -> Self {
        Self { wakes, ..self }
    }

    pub fn with_files(self, files: &[SentFile]) -> Self {
        let relayed = files.iter().filter(|file| file.path().is_none());
        Self {
            attachments: shoal_protocol::files::paths_here(files),
            relayed: relayed.cloned().collect(),
            ..self
        }
    }
}

pub fn shown<'k>(
    db: &Read<'_>,
    received: impl IntoIterator<Item = Received<'k>>,
) -> Result<Vec<Alert>> {
    Ok(received
        .into_iter()
        .map(|received| shown_alert(db.state(), &received))
        .collect())
}

pub fn shown_alert(state: &State, received: &Received<'_>) -> Alert {
    let recipient = received.recipient().map(|id| {
        let named = shoal_store::spaces::named(state, id);
        AlertRecipient {
            number: named.as_ref().and_then(|named| named.number),
            id: id.clone(),
            name: named.map(|named| named.name),
        }
    });
    let number =
        (received.space_id.as_ref()).and_then(|id| shoal_store::spaces::named(state, id)?.number);
    let reader = crate::readers::reader_of(state, received.recipient());
    let mut files = kept_files(state, received.attachments());
    files.extend(relayed::sent(received.relayed_files()));
    Alert {
        id: received.id,
        seq: received.seq,
        created_at: received.created_at,
        kind: received.kind(),
        sender: received.sender,
        recipient,
        space: received.space_name().cloned(),
        space_id: received.space_id.clone(),
        number,
        message: received.message().to_owned(),
        references: (received.references().iter().cloned())
            .map(|mention| mention.read_by(&reader))
            .collect(),
        read: received.read,
        files,
        machine: None,
    }
}

fn kept_files(state: &State, paths: &[PathBuf]) -> Vec<SentFile> {
    (paths.iter())
        .filter_map(|path| shoal_store::space_files::file_at(state, path))
        .map(|file| file.sent())
        .collect()
}

pub fn shown_once_inserted(state: &State, recipient: &SpaceId, alert: &NewAlert) -> Alert {
    let placed = record::Placed {
        id: i64::MAX,
        seq: i64::MAX,
    };
    let kept = Kept::of(alert, placed);
    let receipt = receipts::Receipt::of(alert, placed.id, Some(recipient), false);
    shown_alert(state, &Received::new(&kept, &receipt))
}

pub fn insert(
    tx: &Write<'_>,
    recipient: Option<&SpaceId>,
    alert: &NewAlert,
    for_user: bool,
) -> Result<i64> {
    let place = match alert.joins {
        Some(place) => place,
        None => sharing::open(tx, alert)?,
    };
    let id = sharing::join(tx, place, recipient, alert, for_user)?;
    prune_read(tx);
    Ok(id)
}

fn prune_read(tx: &Write<'_>) {
    let state = tx.state();
    let kept = record::records(&state);
    let beyond = kept.len().saturating_sub(KEPT_READ_ALERTS);
    let pruned = (kept[..beyond].iter()).filter(|kept| !sharing::holds_number(&state, kept));
    record::delete(tx, pruned.map(|kept| kept.id));
}

pub fn delivered(state: &State, alert: &NewAlert) -> Option<i64> {
    deliveries::alert_of(state, alert.delivery.as_ref()?)
}

pub fn record_delivery(tx: &Write<'_>, alert: &NewAlert, id: i64) {
    if let Some(delivery) = &alert.delivery {
        deliveries::record(tx, delivery, id);
    }
}

pub fn marked(state: &State, id: i64) -> Result<MarkedAlert> {
    let kept = get(state, id).with_context(|| format!("no alert {id}"))?;
    Ok(MarkedAlert { id, seq: kept.seq })
}

/// Every alert, since a chat of another repository may hold the files a space
/// of this one sent.
pub fn rebase_attachments(tx: &Write<'_>, source: &Path, destination: &Path) {
    let state = tx.state();
    for received in receipts::every(&state) {
        let moved: Vec<PathBuf> = (received.attachments().iter())
            .map(|path| match path.strip_prefix(source) {
                Ok(inside) => destination.join(inside),
                Err(_) => path.clone(),
            })
            .collect();
        if moved != received.attachments() {
            receipts::change(tx, received.id, received.recipient(), |receipt| {
                receipt.attach(moved);
            });
        }
    }
}

#[cfg(test)]
mod tests;
