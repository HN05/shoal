use std::path::PathBuf;

use super::super::About;
use super::super::receipts::{self, Receipt};
use super::*;

#[derive(Clone)]
pub struct Seeded {
    pub(in super::super) alert: Kept,
    pub(in super::super) receipt: Receipt,
}

impl Kept {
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
    pub fn marked_read(mut self) -> Self {
        self.receipt.read = true;
        self
    }

    pub fn recorded_at(mut self, at: UnixTime) -> Self {
        self.alert.created_at = at;
        self
    }

    pub fn sent_by(mut self, sender: &str) -> Self {
        self.alert.sender = Sender::Space;
        self.alert.space_id = Some(SpaceId::from(sender));
        self
    }

    pub fn about(mut self, subject: &str) -> Self {
        self.alert.subject = Some(subject.into());
        self
    }

    pub fn carrying_final_message(mut self) -> Self {
        self.receipt.mark_in_chat();
        self
    }

    pub fn attaching(mut self, paths: &[&str]) -> Self {
        self.receipt
            .attach(paths.iter().map(PathBuf::from).collect());
        self
    }

    pub fn seed(self, tx: &Write<'_>) {
        put(tx, self.alert);
        receipts::put(tx, self.receipt);
    }
}
