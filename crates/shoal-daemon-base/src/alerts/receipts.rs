//! What each recipient of an alert did with it, and the copies of its files
//! that the recipient's space keeps.
use std::ops::Deref;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::subscriptions::changes::Affected;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use super::record::{self, Kept, KeptKind, alert_key};
use super::{About, NewAlert, relayed};

shoal_store::stored_record! {
    /// One recipient's receipt of an alert, by the alert's number and the
    /// recipient, which goes with the alert. It outlasts the record of the
    /// recipient's space until this machine forgets that space.
    pub(crate) ReceiptKind(Receipt) kind alert_receipts {
        const REFERENCES: &'static [Reference<Receipt>] = &[Reference::kind::<KeptKind>(
            "alert",
            |receipt| Some(alert_key(receipt.alert_id)),
            OnRemove::Refuse,
        )];
        const INDEXES: &'static [Index<Receipt>] = &[BY_ALERT, BY_RECIPIENT, UNREAD];

        fn key(receipt: &Receipt) -> Key {
            receipt_key(receipt.alert_id, &receipt.recipient_id)
        }

        fn space(receipt: &Receipt) -> Option<SpaceId> {
            receipt.recipient_id.clone().unless_root()
        }

        fn affects(_state: &State, receipt: &Receipt) -> Vec<Affected> {
            let space = receipt.recipient().cloned().map(Affected::Space);
            [Affected::Alert(receipt.alert_id)].into_iter().chain(space).collect()
        }
    }
    schema = crate::SCHEMA;
    writer = ReceiptWriter;
    samples = tests::receipts();
}

const BY_ALERT: Index<Receipt> = Index {
    name: "by_alert",
    key: |receipt| Some(alert_key(receipt.alert_id)),
};

const BY_RECIPIENT: Index<Receipt> = Index {
    name: "by_recipient",
    key: |receipt| Some(recipient_key(&receipt.recipient_id)),
};

/// The unread receipts of each recipient.
const UNREAD: Index<Receipt> = Index {
    name: "unread",
    key: |receipt| (!receipt.read).then(|| recipient_key(&receipt.recipient_id)),
};

fn recipient_key(recipient: &SpaceId) -> Key {
    Key::new(recipient.as_str())
}

fn receipt_key(alert: i64, recipient: &SpaceId) -> Key {
    Key::new(format!("{alert}/{recipient}"))
}

/// The number of the alert that the receipt of `key` is of.
pub(super) fn alert_of(key: &Key) -> Option<i64> {
    let (number, _) = key.as_str().split_once('/')?;
    number.parse().ok()
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Receipt {
    alert_id: i64,
    /// The space, or space 0 for the user.
    recipient_id: SpaceId,
    pub(super) read: bool,
    pub(super) wakes: bool,
    /// Whether the user receives the alert should the space go before its
    /// agent reads it.
    for_user: bool,
    /// Whether it carries a turn's final message.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    in_chat: bool,
    /// The copies of the alert's files that the recipient's space keeps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    attachments: Vec<PathBuf>,
}

impl Receipt {
    /// The unread receipt `recipient`, or the user without one, takes of
    /// `alert`, numbered `id`.
    pub(super) fn of(
        alert: &NewAlert,
        id: i64,
        recipient: Option<&SpaceId>,
        for_user: bool,
    ) -> Self {
        Self {
            alert_id: id,
            recipient_id: SpaceId::or_root(recipient),
            read: false,
            // The user has no turn to start.
            wakes: alert.wakes && recipient.is_some(),
            for_user,
            in_chat: false,
            attachments: alert.attachments.clone(),
        }
    }

    fn recipient(&self) -> Option<&SpaceId> {
        (!self.recipient_id.is_root()).then_some(&self.recipient_id)
    }

    pub(super) fn attach(&mut self, paths: Vec<PathBuf>) {
        self.attachments = paths;
    }

    pub(super) fn mark_in_chat(&mut self) {
        self.in_chat = true;
    }
}

/// An alert as one recipient has it.
#[derive(Debug, Clone, Copy)]
pub struct Received<'s> {
    alert: &'s Kept,
    receipt: &'s Receipt,
    pub read: bool,
    /// Whether it starts an idle agent's next turn.
    pub wakes: bool,
    /// Whether the user receives it should its space go before its agent
    /// reads it.
    pub for_user: bool,
}

impl Deref for Received<'_> {
    type Target = Kept;

    fn deref(&self) -> &Kept {
        self.alert
    }
}

impl<'s> Received<'s> {
    pub(super) fn new(alert: &'s Kept, receipt: &'s Receipt) -> Self {
        Self {
            alert,
            receipt,
            read: receipt.read,
            wakes: receipt.wakes,
            for_user: receipt.for_user,
        }
    }

    /// The space it is for, none for the user.
    pub fn recipient(&self) -> Option<&'s SpaceId> {
        self.receipt.recipient()
    }

    /// The paths of Shoal's copies it attaches, in its order.
    pub fn attachments(&self) -> &'s [PathBuf] {
        &self.receipt.attachments
    }

    pub(super) fn in_chat(&self) -> bool {
        self.receipt.in_chat
    }

    /// Whether the receipt goes once this machine forgets the space
    /// `forgotten`, which sent the alert or received it: an alert to the
    /// user stays for the user's retention, and one whose other party a
    /// restore may still bring back waits for that party's restore window.
    fn ends_with(&self, state: &State, forgotten: &SpaceId) -> bool {
        let parties = [self.sending_space(), self.recipient()];
        if self.recipient().is_none() || !parties.contains(&Some(forgotten)) {
            return false;
        }
        !(parties.into_iter().flatten())
            .filter(|party| *party != forgotten)
            .any(|party| shoal_store::removed_spaces::is_removed(state, party))
    }

    /// The alert to record again for another recipient, with its files.
    pub fn resent(&self) -> NewAlert {
        NewAlert {
            kind: self.kind(),
            sender: self.sender,
            about: About {
                name: self.space_name().cloned(),
                id: self.space_id.clone(),
                subject: None,
            },
            message: self.message().to_owned(),
            references: self.references().to_vec(),
            attachments: self.attachments().to_vec(),
            relayed: relayed::sent(self.relayed_files()),
            delivery: None,
            joins: None,
            wakes: self.wakes,
            ongoing: None,
            also_of: None,
            owner_step: None,
        }
    }
}

/// `receipt` with its alert, which the store keeps as long as the receipt.
fn joined<'s>(state: &'s State, receipt: &'s Receipt) -> Received<'s> {
    let alert = record::get(state, receipt.alert_id).expect("a receipt goes with its alert");
    Received::new(alert, receipt)
}

fn found<'s>(state: &'s State, index: &Index<Receipt>, value: &Key) -> Vec<Received<'s>> {
    let receipts = state.find::<ReceiptKind>(index, value);
    receipts.map(|receipt| joined(state, receipt)).collect()
}

/// The alert `id` as `recipient`, or the user without one, has it.
pub fn received<'s>(
    state: &'s State,
    id: i64,
    recipient: Option<&SpaceId>,
) -> Option<Received<'s>> {
    let key = receipt_key(id, &SpaceId::or_root(recipient));
    let receipt = state.get::<ReceiptKind>(&key)?;
    Some(joined(state, receipt))
}

/// The alert `id` as each of its recipients here has it.
pub fn receipts(state: &State, id: i64) -> Vec<Received<'_>> {
    found(state, &BY_ALERT, &alert_key(id))
}

/// Every alert as each of its recipients here has it, in the order this
/// machine recorded the alerts.
pub fn every(state: &State) -> Vec<Received<'_>> {
    let receipts = state.all::<ReceiptKind>();
    let mut every: Vec<Received<'_>> = receipts.map(|receipt| joined(state, receipt)).collect();
    every.sort_by_key(|received| received.seq);
    every
}

/// The alerts of the space `recipient`, or of the user without one, in the
/// order this machine recorded them.
pub fn of_recipient<'s>(state: &'s State, recipient: Option<&SpaceId>) -> Vec<Received<'s>> {
    let recipient = recipient_key(&SpaceId::or_root(recipient));
    let mut received = found(state, &BY_RECIPIENT, &recipient);
    received.sort_by_key(|received| received.seq);
    received
}

/// The unread alerts of the space `recipient`, or of the user without one,
/// in the order of their numbers.
pub fn unread_of<'s>(state: &'s State, recipient: Option<&SpaceId>) -> Vec<Received<'s>> {
    let recipient = recipient_key(&SpaceId::or_root(recipient));
    let mut received = found(state, &UNREAD, &recipient);
    received.sort_by_key(|received| received.id);
    received
}

/// Keep `receipt`, in place of the one its recipient had of the alert.
pub(super) fn put(tx: &Write<'_>, receipt: Receipt) {
    tx.put(&ReceiptWriter::new(), receipt);
}

/// Change with `change` the receipt `recipient`, or the user without one,
/// has of the alert `id`, if any.
pub(super) fn change(
    tx: &Write<'_>,
    id: i64,
    recipient: Option<&SpaceId>,
    change: impl FnOnce(&mut Receipt),
) {
    let state = tx.state();
    if let Some(received) = received(&state, id, recipient) {
        let mut receipt = received.receipt.clone();
        change(&mut receipt);
        put(tx, receipt);
    }
}

/// Give the receipts of the alert `from` to the alert `to`, which takes its
/// place.
pub(super) fn renumber(tx: &Write<'_>, from: i64, to: i64) {
    for received in receipts(&tx.state(), from) {
        let receipt = Receipt {
            alert_id: to,
            ..received.receipt.clone()
        };
        put(tx, receipt);
        remove(tx, from, received.recipient());
    }
}

/// Remove the receipt alone, whatever that leaves of its alert.
fn remove(tx: &Write<'_>, id: i64, recipient: Option<&SpaceId>) -> bool {
    let key = receipt_key(id, &SpaceId::or_root(recipient));
    tx.remove(&ReceiptWriter::new(), &key)
}

pub(super) fn remove_all(tx: &Write<'_>, id: i64) {
    for received in receipts(&tx.state(), id) {
        remove(tx, id, received.recipient());
    }
}

/// Delete the alerts `ids` for `recipient`, or for the user without one, and
/// each alert that no recipient is left of; whether the recipient had any.
pub fn delete_for(
    tx: &Write<'_>,
    recipient: Option<&SpaceId>,
    ids: impl IntoIterator<Item = i64>,
) -> bool {
    let mut deleted = false;
    for id in ids {
        if remove(tx, id, recipient) {
            deleted = true;
            delete_without_recipients(tx, id);
        }
    }
    deleted
}

/// Delete the alert `id` once it has no recipient, here or on another
/// machine, and none awaits it.
pub(super) fn delete_without_recipients(tx: &Write<'_>, id: i64) {
    let state = tx.state();
    let elsewhere = record::get(&state, id)
        .is_some_and(|kept| kept.shares_number() || !kept.read_elsewhere().is_empty());
    if !elsewhere && receipts(&state, id).is_empty() {
        record::delete(tx, [id]);
    }
}

/// Delete the alerts the space `id` sent or received for each recipient that
/// its removal leaves no other party to keep them for, once this machine
/// forgets the space.
pub fn forget_space(tx: &Write<'_>, id: &SpaceId) {
    let state = tx.state();
    let ended = (every(&state).into_iter()).filter(|received| received.ends_with(&state, id));
    for received in ended {
        delete_for(tx, received.recipient(), [received.id]);
    }
    let state = tx.state();
    let read_elsewhere = (record::records(&state).into_iter()).filter(|kept| {
        kept.sending_space() == Some(id)
            && !kept.shares_number()
            && receipts(&state, kept.id).is_empty()
    });
    record::delete(tx, read_elsewhere.map(|kept| kept.id));
}

/// Whether a recipient here has yet to read the alert `id`.
pub fn unread(state: &State, id: i64) -> bool {
    (receipts(state, id).iter()).any(|received| !received.read)
}

#[cfg(any(test, feature = "test-support"))]
impl Received<'_> {
    /// It, to seed with changes.
    pub fn to_seed(&self) -> record::Seeded {
        record::Seeded {
            alert: self.alert.clone(),
            receipt: self.receipt.clone(),
        }
    }
}

#[cfg(test)]
mod tests;
