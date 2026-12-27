use std::path::PathBuf;

use super::super::About;
use super::super::receipts::{self, Receipt};
use super::*;

/// An alert with its one recipient's receipt, to seed.
#[derive(Clone)]
pub struct Seeded {
    pub(in super::super) alert: Kept,
    pub(in super::super) receipt: Receipt,
}

impl Kept {
    /// An unread alert numbered `id` at the same place, which Shoal sent
    /// at time 0 to the space `recipient` or to the user with
    /// [`SpaceId::ROOT`], saying `message`.
    pub fn seeded(id: i64, recipient: &str, message: &str) -> Seeded {
        let alert = NewAlert::shoal(AlertKind::Message, About::default(), message.into());
        let recipient = SpaceId::from(recipient);
        let kept = Self::of(&alert, Placed { id, seq: id });
        Seeded {
            alert: Self {
                created_at: UnixTime::EPOCH,
                ..kept
            },
            receipt: Receipt::of(&alert, id, Some(&recipient), false),
        }
    }
}

impl Seeded {
    /// It, read.
    pub fn marked_read(mut self) -> Self {
        self.receipt.read = true;
        self
    }

    /// It, recorded at `at`.
    pub fn recorded_at(mut self, at: UnixTime) -> Self {
        self.alert.created_at = at;
        self
    }

    /// It, sent by the agent of the space `sender`.
    pub fn sent_by(mut self, sender: &str) -> Self {
        self.alert.sender = Sender::Space;
        self.alert.space_id = Some(SpaceId::from(sender));
        self
    }

    /// It, about the request `subject`.
    pub fn about(mut self, subject: &str) -> Self {
        self.alert.subject = Some(subject.into());
        self
    }

    /// It, carrying a turn's final message.
    pub fn carrying_final_message(mut self) -> Self {
        self.receipt.mark_in_chat();
        self
    }

    /// It, attaching Shoal's copies at `paths`.
    pub fn attaching(mut self, paths: &[&str]) -> Self {
        self.receipt
            .attach(paths.iter().map(PathBuf::from).collect());
        self
    }

    /// Keep it in `tx`, in place of the alert of its number.
    pub fn seed(self, tx: &Write<'_>) {
        put(tx, self.alert);
        receipts::put(tx, self.receipt);
    }
}
