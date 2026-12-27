//! The alert record, for the user (see [`crate::notifications`]) or for a
//! space's agent. Files attached to an alert are Shoal's copies, which
//! their space's attached files keep.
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

/// Route each change to an alert to what `D` finds depending on the space
/// the alert goes to.
pub fn space_dependents<D: shoal_store::watches::SpaceDependents>() -> shoal_store::watches::Interest
{
    shoal_store::watches::Interest::space_dependents::<receipts::ReceiptKind, D>()
}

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
pub const MAX_UNREAD: usize = 50;
pub const MAX_UNREAD_BYTES: usize = 40 * 1024;

/// Why a space's agent takes no new alert. Its recipient's state refuses
/// it, which the sender may expect, unlike a store failure.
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

/// Refuse what a process of `space` asks where it would reach an inbox and
/// the space is the machine's own work: a CI job's step may run a fork's
/// code, so Shoal alone reports on such work.
pub fn ensure_tells(state: &State, space: &SpaceId) -> Result<()> {
    ensure!(
        !shoal_store::tree::is_machine_work(state, space),
        "the machine's own work holds no permission to notify anyone; Shoal reports how it ends"
    );
    Ok(())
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
    /// The entities its message references, by their whole selectors.
    pub references: Vec<Mention>,
    pub attachments: Vec<PathBuf>,
    pub relayed: Vec<SentFile>,
    /// The delivery from another machine it stands for, which queues it
    /// once however often that machine sends it.
    pub delivery: Option<DeliveryId>,
    /// The place of the alert already recorded here that its recipient
    /// receives, one of a set's members; none records one of its own.
    pub joins: Option<i64>,
    /// Whether it starts an idle agent's next turn, rather than waiting
    /// for the agent's next activity.
    pub wakes: bool,
    /// The condition of this machine it reports, which each recipient hears
    /// of once until it clears.
    pub ongoing: Option<Ongoing>,
    /// The space whose own event this machine's news also is, when it is one,
    /// whose agent and coordinator the event's own alert tells.
    pub also_of: Option<SpaceId>,
    /// What this machine's owner can do about it, which only their copy
    /// says.
    pub owner_step: Option<String>,
}

impl NewAlert {
    /// Its message with each reference in plain text by whole selector,
    /// for a machine that cannot read the references where they were
    /// written.
    pub fn whole_message(&self) -> String {
        shoal_protocol::references::rendered_mentions(&self.message, &self.references)
    }

    /// Shoal's alert of `kind` about `about`, without files, which wakes
    /// its recipient as its kind does by default.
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

    /// The alert, ending with `step` in its owner's copy: a sentence on what
    /// they can do about it, which no agent is asked to do.
    pub fn for_owner(self, step: impl Into<String>) -> Self {
        Self {
            owner_step: Some(step.into()),
            ..self
        }
    }

    /// The alert as this machine's owner reads it.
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

    /// The alert, as news of `ongoing`.
    pub fn while_ongoing(self, ongoing: Ongoing) -> Self {
        Self {
            ongoing: Some(ongoing),
            ..self
        }
    }

    /// The alert, as news of an event that `space` and its coordinator hear
    /// of otherwise.
    pub fn also_of(self, space: SpaceId) -> Self {
        Self {
            also_of: Some(space),
            ..self
        }
    }

    /// The alert, waking its recipient as `wakes` says whatever its kind
    /// does by default.
    pub fn waking(self, wakes: bool) -> Self {
        Self { wakes, ..self }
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

/// The alerts `received`, as a listing shows them, each with its files.
pub fn shown<'k>(
    db: &Read<'_>,
    received: impl IntoIterator<Item = Received<'k>>,
) -> Result<Vec<Alert>> {
    Ok(received
        .into_iter()
        .map(|received| shown_alert(db.state(), &received))
        .collect())
}

/// The alert `received`, with the spaces it names as the store records them
/// now, the entities it references in its recipient's numbering, and its
/// files.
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

/// The records of the files this machine keeps at `paths`, in their
/// order. A copy whose record is gone is left out.
fn kept_files(state: &State, paths: &[PathBuf]) -> Vec<SentFile> {
    (paths.iter())
        .filter_map(|path| shoal_store::space_files::file_at(state, path))
        .map(|file| file.sent())
        .collect()
}

/// `alert` as its agent would receive it once [`insert`] records it for
/// the space `recipient`, numbered and placed as far as either goes, so its
/// size bounds that of the recorded one.
pub fn shown_once_inserted(state: &State, recipient: &SpaceId, alert: &NewAlert) -> Alert {
    let placed = record::Placed {
        id: i64::MAX,
        seq: i64::MAX,
    };
    let kept = Kept::of(alert, placed);
    let receipt = receipts::Receipt::of(alert, placed.id, Some(recipient), false);
    shown_alert(state, &Received::new(&kept, &receipt))
}

/// Record `alert` for the space `recipient`, or for the user, space 0,
/// without one, in the caller's transaction: as another recipient of the
/// alert it joins, or under the next number of the hub's sequence while
/// this machine takes part in one, pruning the oldest read alerts beyond
/// those kept. Returns its ID.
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

/// Delete the oldest alerts beyond the [`RETAINED`] newest that each
/// recipient read, here and on other machines.
fn prune_read(tx: &Write<'_>) {
    let state = tx.state();
    let kept = record::records(&state);
    let beyond = kept.len().saturating_sub(RETAINED);
    let pruned = (kept[..beyond].iter()).filter(|kept| !sharing::holds_number(&state, kept));
    record::delete(tx, pruned.map(|kept| kept.id));
}

/// The alert that stands for the delivery `alert` comes by, while this
/// machine keeps it.
pub fn delivered(state: &State, alert: &NewAlert) -> Option<i64> {
    deliveries::alert_of(state, alert.delivery.as_ref()?)
}

/// Record that the alert `id` stands for the delivery `alert` comes by, if
/// it comes by one, as an identical unread alert stands for a new one.
pub fn record_delivery(tx: &Write<'_>, alert: &NewAlert, id: i64) {
    if let Some(delivery) = &alert.delivery {
        deliveries::record(tx, delivery, id);
    }
}

/// The alert `id` this machine keeps, as a request names it.
pub fn marked(state: &State, id: i64) -> Result<MarkedAlert> {
    let kept = get(state, id).with_context(|| format!("no alert {id}"))?;
    Ok(MarkedAlert { id, seq: kept.seq })
}

/// Point the attached paths of every alert from `source` to
/// `destination`, in the transaction that moves a repository's directory
/// there. Any alert may hold the files a space of that repository sent,
/// such as one to a chat of another repository.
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
