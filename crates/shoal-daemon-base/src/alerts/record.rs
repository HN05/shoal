//! The record of each alert this machine keeps, with the indexes its
//! queries read, and the changes its writers make to one.
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::{AlertKind, Sender};
use shoal_protocol::references::Mention;
use shoal_protocol::space_names::SpaceName;
use shoal_store::kinds::Index;
use shoal_store::{Key, State, Write};

use super::relayed::{self, StoredFile};
use super::{About, NewAlert};
use crate::time::UnixTime;
use shoal_protocol::subscriptions::changes::Affected;

shoal_store::stored_record! {
    /// An alert, by its number. It outlasts the record of the space it is
    /// for until this machine forgets that space.
    pub(crate) KeptKind(Kept) kind alerts {
        const UNIQUE: &'static [Index<Kept>] = &[BY_PLACE];
        const INDEXES: &'static [Index<Kept>] = &[BY_RECIPIENT, UNREAD];

        fn key(kept: &Kept) -> Key {
            alert_key(kept.id)
        }

        fn space(kept: &Kept) -> Option<SpaceId> {
            kept.recipient_id.clone().unless_root()
        }

        fn affects(_state: &State, kept: &Kept) -> Vec<Affected> {
            let space = kept.recipient().cloned().map(Affected::Space);
            [Affected::Alert(kept.id)].into_iter().chain(space).collect()
        }
    }
    schema = crate::SCHEMA;
    writer = KeptWriter;
    samples = tests::alerts();
}

/// Each alert's place, which no two alerts share.
const BY_PLACE: Index<Kept> = Index {
    name: "by_place",
    key: |kept| Some(Key::new(kept.seq.to_string())),
};

/// The alerts of each recipient.
const BY_RECIPIENT: Index<Kept> = Index {
    name: "by_recipient",
    key: |kept| Some(Key::new(kept.recipient_id.as_str())),
};

/// The unread alerts of each recipient.
const UNREAD: Index<Kept> = Index {
    name: "unread",
    key: |kept| (!kept.read).then(|| Key::new(kept.recipient_id.as_str())),
};

/// The key of the alert numbered `id`.
pub(super) fn alert_key(id: i64) -> Key {
    Key::new(id.to_string())
}

/// An alert as this machine keeps it: its number and place, when it was
/// recorded, who sent it and for whom, the space it names by ID and by
/// name, its marks, what it says, and its files: the paths of Shoal's
/// copies this machine keeps, and the records of those another machine
/// keeps, which relayed it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Kept {
    pub id: i64,
    pub seq: i64,
    pub created_at: UnixTime,
    pub sender: Sender,
    /// The space it is for, or space 0 for the user.
    pub recipient_id: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<SpaceId>,
    pub read: bool,
    pub wakes: bool,
    /// Whether the user receives it should its space go before its agent
    /// reads it.
    pub for_user: bool,
    /// Whether it carries a turn's final message.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    in_chat: bool,
    kind: AlertKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    space: Option<SpaceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    subject: Option<String>,
    message: String,
    /// The entities its message references, by their whole selectors.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    references: Vec<Mention>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    attachments: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    relayed_files: Vec<StoredFile>,
}

/// Where a new alert goes and how it is marked.
pub(super) struct Placed<'a> {
    pub id: i64,
    pub seq: i64,
    pub recipient: Option<&'a SpaceId>,
    pub for_user: bool,
}

impl Kept {
    /// The record of `alert`, as `placed` places it, recorded now.
    pub(super) fn of(alert: &NewAlert, placed: Placed<'_>) -> Self {
        Self {
            id: placed.id,
            seq: placed.seq,
            created_at: UnixTime::now(),
            sender: alert.sender,
            recipient_id: SpaceId::or_root(placed.recipient),
            space_id: alert.about.id.clone(),
            read: false,
            // The user has no turn to start.
            wakes: alert.wakes && placed.recipient.is_some(),
            for_user: placed.for_user,
            in_chat: false,
            kind: alert.kind,
            space: alert.about.name.clone(),
            subject: alert.about.subject.clone(),
            message: alert.message.clone(),
            references: alert.references.clone(),
            attachments: alert.attachments.clone(),
            relayed_files: relayed::stored(&alert.relayed),
        }
    }

    /// Whether it says what `alert` says, from the same sender about the
    /// same space, whatever request each asks about. Names repeat: an alert
    /// names the space its ID names, and is the same as another only when
    /// both name that space.
    pub fn says(&self, alert: &NewAlert) -> bool {
        self.sender == alert.sender
            && self.space_id == alert.about.id
            && self.space == alert.about.name
            && self.kind == alert.kind
            && self.message == alert.message
            && self.references == alert.references
            && relayed::sent(&self.relayed_files) == alert.relayed
    }

    pub fn kind(&self) -> AlertKind {
        self.kind
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn references(&self) -> &[Mention] {
        &self.references
    }

    /// The key of the request it asks about.
    pub fn subject(&self) -> Option<&str> {
        self.subject.as_deref()
    }

    /// The paths of Shoal's copies it attaches, in its order.
    pub fn attachments(&self) -> &[PathBuf] {
        &self.attachments
    }

    /// The space it is for, none for the user.
    pub fn recipient(&self) -> Option<&SpaceId> {
        (!self.recipient_id.is_root()).then_some(&self.recipient_id)
    }

    /// The space that sent it, which it names; none for the user's and
    /// Shoal's.
    fn sending_space(&self) -> Option<&SpaceId> {
        (self.sender == Sender::Space)
            .then_some(self.space_id.as_ref())
            .flatten()
    }

    /// Whether it goes once this machine forgets the space `forgotten`,
    /// which sent or received it: an alert to the user stays for the
    /// user's retention, and one whose other party a restore may still
    /// bring back waits for that party's restore window.
    fn ends_with(&self, state: &State, forgotten: &SpaceId) -> bool {
        let parties = [self.sending_space(), self.recipient()];
        if self.recipient_id.is_root() || !parties.contains(&Some(forgotten)) {
            return false;
        }
        !(parties.into_iter().flatten())
            .filter(|party| *party != forgotten)
            .any(|party| shoal_store::removed_spaces::is_removed(state, party))
    }

    /// Attach the copies at `paths` in place of those it attached.
    pub(super) fn attach(&mut self, paths: Vec<PathBuf>) {
        self.attachments = paths;
    }

    pub(super) fn mark_in_chat(&mut self) {
        self.in_chat = true;
    }

    pub(super) fn in_chat(&self) -> bool {
        self.in_chat
    }

    pub(super) fn space_name(&self) -> Option<&SpaceName> {
        self.space.as_ref()
    }

    pub(super) fn relayed_files(&self) -> &[StoredFile] {
        &self.relayed_files
    }

    /// The alert to record again for another recipient, with its files.
    pub fn resent(self) -> NewAlert {
        NewAlert {
            kind: self.kind,
            sender: self.sender,
            about: About {
                name: self.space,
                id: self.space_id,
                subject: None,
            },
            message: self.message,
            references: self.references,
            attachments: self.attachments,
            relayed: relayed::sent(&self.relayed_files),
            delivery: None,
            wakes: self.wakes,
            ongoing: None,
            also_of: None,
            owner_step: None,
        }
    }
}

/// Alerts as the tests of the subsystems that read them seed them.
#[cfg(any(test, feature = "test-support"))]
impl Kept {
    /// An unread alert numbered `id` at the same place, which Shoal sent
    /// at time 0 to the space `recipient` or to the user with
    /// [`SpaceId::ROOT`], saying `message`.
    pub fn seeded(id: i64, recipient: &str, message: &str) -> Self {
        let alert = NewAlert::shoal(AlertKind::Message, About::default(), message.into());
        let recipient = SpaceId::from(recipient);
        let placed = Placed {
            id,
            seq: id,
            recipient: Some(&recipient),
            for_user: false,
        };
        Self {
            created_at: UnixTime::EPOCH,
            ..Self::of(&alert, placed)
        }
    }

    /// It, read.
    pub fn marked_read(self) -> Self {
        Self { read: true, ..self }
    }

    /// It, recorded at `at`.
    pub fn recorded_at(self, at: UnixTime) -> Self {
        Self {
            created_at: at,
            ..self
        }
    }

    /// It, sent by the agent of the space `sender`.
    pub fn sent_by(self, sender: &str) -> Self {
        Self {
            sender: Sender::Space,
            space_id: Some(SpaceId::from(sender)),
            ..self
        }
    }

    /// It, about the request `subject`.
    pub fn about(self, subject: &str) -> Self {
        Self {
            subject: Some(subject.into()),
            ..self
        }
    }

    /// It, carrying a turn's final message.
    pub fn carrying_final_message(self) -> Self {
        Self {
            in_chat: true,
            ..self
        }
    }

    /// It, attaching Shoal's copies at `paths`.
    pub fn attaching(self, paths: &[&str]) -> Self {
        Self {
            attachments: paths.iter().map(PathBuf::from).collect(),
            ..self
        }
    }

    /// Keep it in `tx`, in place of the alert of its number.
    pub fn seed(self, tx: &Write<'_>) {
        put(tx, self);
    }
}

/// The alert numbered `id`.
pub fn get(state: &State, id: i64) -> Option<&Kept> {
    state.get::<KeptKind>(&alert_key(id))
}

/// Every alert this machine keeps, in the order it recorded them.
pub fn every(state: &State) -> Vec<&Kept> {
    let mut every: Vec<&Kept> = state.all::<KeptKind>().collect();
    every.sort_by_key(|kept| kept.seq);
    every
}

/// The alerts of the space `recipient`, or of the user without one, in the
/// order this machine recorded them.
pub fn of_recipient<'s>(state: &'s State, recipient: Option<&SpaceId>) -> Vec<&'s Kept> {
    let recipient = Key::new(SpaceId::or_root(recipient).as_str());
    let mut kept: Vec<&Kept> = state.find::<KeptKind>(&BY_RECIPIENT, &recipient).collect();
    kept.sort_by_key(|kept| kept.seq);
    kept
}

/// The unread alerts of the space `recipient`, or of the user without one,
/// in the order of their numbers.
pub fn unread_of(state: &State, recipient: Option<&SpaceId>) -> Vec<Kept> {
    let recipient = Key::new(SpaceId::or_root(recipient).as_str());
    let mut kept: Vec<Kept> = state
        .find::<KeptKind>(&UNREAD, &recipient)
        .cloned()
        .collect();
    kept.sort_by_key(|kept| kept.id);
    kept
}

/// Keep `kept`, in place of the alert of its number.
pub(super) fn put(tx: &Write<'_>, kept: Kept) {
    tx.put(&KeptWriter::new(), kept);
}

/// Change the alert numbered `id` with `change`; whether there was one.
pub(super) fn change(tx: &Write<'_>, id: i64, change: impl FnOnce(&mut Kept)) -> bool {
    let Some(mut kept) = get(&tx.state(), id).cloned() else {
        return false;
    };
    change(&mut kept);
    put(tx, kept);
    true
}

/// Delete the alerts the space `id` sent or received that its removal
/// leaves no other party to keep, once this machine forgets the space.
pub fn forget_space(tx: &Write<'_>, id: &SpaceId) {
    let state = tx.state();
    let ended: Vec<i64> = (state.all::<KeptKind>())
        .filter(|kept| kept.ends_with(&state, id))
        .map(|kept| kept.id)
        .collect();
    delete(tx, ended);
}

/// Delete the alerts `ids`; whether there were any.
pub fn delete(tx: &Write<'_>, ids: impl IntoIterator<Item = i64>) -> bool {
    let mut deleted = false;
    for id in ids {
        deleted |= tx.remove(&KeptWriter::new(), &alert_key(id));
    }
    deleted
}

#[cfg(test)]
mod tests;
