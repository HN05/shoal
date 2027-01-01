use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::delivery_ids::DeliveryId;
use shoal_ids::member_ids::MemberId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::{AlertKind, AlertRecipient, Sender};
use shoal_protocol::references::Mention;
use shoal_protocol::space_names::SpaceName;
use shoal_store::kinds::Index;
use shoal_store::{Key, State, Write};

use super::relayed::{self, StoredFile};
use super::{NewAlert, deliveries, receipts};
use crate::time::UnixTime;
use shoal_protocol::subscriptions::changes::Affected;

shoal_store::stored_record! {
    pub(crate) KeptKind(Kept) kind alerts {
        const UNIQUE: &'static [Index<Kept>] = &[BY_PLACE];

        fn key(kept: &Kept) -> Key {
            alert_key(kept.id)
        }

        fn affects(_state: &State, kept: &Kept) -> Vec<Affected> {
            vec![Affected::Alert(kept.id)]
        }
    }
    schema = crate::SCHEMA;
    writer = KeptWriter;
    samples = tests::alerts();
}

const BY_PLACE: Index<Kept> = Index {
    name: "by_place",
    key: |kept| Some(place_key(kept.seq)),
};

fn place_key(place: i64) -> Key {
    Key::new(place.to_string())
}

pub(super) fn alert_key(id: i64) -> Key {
    Key::new(id.to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Kept {
    pub id: i64,
    pub seq: i64,
    pub created_at: UnixTime,
    pub sender: Sender,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<SpaceId>,
    kind: AlertKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    space: Option<SpaceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    subject: Option<String>,
    message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    references: Vec<Mention>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    relayed_files: Vec<StoredFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shared: Option<Shared>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum Shared {
    Sent {
        delivery: DeliveryId,
        machines: BTreeSet<MemberId>,
        read_by: Vec<AlertRecipient>,
    },
    Copy {
        owner: MemberId,
        delivery: DeliveryId,
    },
    ReturnedCopy {
        owner: MemberId,
    },
}

#[derive(Clone, Copy)]
pub(super) struct Placed {
    pub id: i64,
    pub seq: i64,
}

impl Kept {
    pub(super) fn of(alert: &NewAlert, placed: Placed) -> Self {
        Self {
            id: placed.id,
            seq: placed.seq,
            created_at: UnixTime::now(),
            sender: alert.sender,
            space_id: alert.about.id.clone(),
            kind: alert.kind,
            space: alert.about.name.clone(),
            subject: alert.about.subject.clone(),
            message: alert.message.clone(),
            references: alert.references.clone(),
            relayed_files: relayed::stored(&alert.relayed),
            shared: None,
        }
    }

    pub(super) fn shared(self, shared: Shared) -> Self {
        Self {
            shared: Some(shared),
            ..self
        }
    }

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

    pub fn subject(&self) -> Option<&str> {
        self.subject.as_deref()
    }

    pub(super) fn sending_space(&self) -> Option<&SpaceId> {
        (self.sender == Sender::Space)
            .then_some(self.space_id.as_ref())
            .flatten()
    }

    pub fn is_copy(&self) -> bool {
        self.owner().is_some()
    }

    pub fn owner(&self) -> Option<&MemberId> {
        match &self.shared {
            Some(Shared::Copy { owner, .. } | Shared::ReturnedCopy { owner }) => Some(owner),
            Some(Shared::Sent { .. }) | None => None,
        }
    }

    pub fn awaited_copy(&self) -> Option<(&MemberId, &DeliveryId)> {
        match &self.shared {
            Some(Shared::Copy { owner, delivery }) => Some((owner, delivery)),
            Some(Shared::ReturnedCopy { .. } | Shared::Sent { .. }) | None => None,
        }
    }

    pub fn sent_elsewhere(&self) -> Option<(&DeliveryId, &BTreeSet<MemberId>)> {
        match &self.shared {
            Some(Shared::Sent {
                delivery, machines, ..
            }) => Some((delivery, machines)),
            Some(Shared::Copy { .. } | Shared::ReturnedCopy { .. }) | None => None,
        }
    }

    pub fn read_elsewhere(&self) -> &[AlertRecipient] {
        match &self.shared {
            Some(Shared::Sent { read_by, .. }) => read_by,
            Some(Shared::Copy { .. } | Shared::ReturnedCopy { .. }) | None => &[],
        }
    }

    pub(super) fn shares_number(&self) -> bool {
        self.awaited_copy().is_some()
            || (self.sent_elsewhere()).is_some_and(|(_, machines)| !machines.is_empty())
    }

    pub(super) fn share(&mut self, shared: Shared) {
        self.shared = Some(shared);
    }

    pub(super) fn space_name(&self) -> Option<&SpaceName> {
        self.space.as_ref()
    }

    pub(super) fn relayed_files(&self) -> &[StoredFile] {
        &self.relayed_files
    }
}

pub fn get(state: &State, id: i64) -> Option<&Kept> {
    state.get::<KeptKind>(&alert_key(id))
}

pub fn at_place(state: &State, place: i64) -> Option<&Kept> {
    state.find::<KeptKind>(&BY_PLACE, &place_key(place)).next()
}

pub fn records(state: &State) -> Vec<&Kept> {
    let mut every: Vec<&Kept> = state.all::<KeptKind>().collect();
    every.sort_by_key(|kept| kept.seq);
    every
}

pub(super) fn put(tx: &Write<'_>, kept: Kept) {
    tx.put(&KeptWriter::new(), kept);
}

pub(super) fn change(tx: &Write<'_>, id: i64, change: impl FnOnce(&mut Kept)) -> bool {
    let Some(mut kept) = get(&tx.state(), id).cloned() else {
        return false;
    };
    change(&mut kept);
    put(tx, kept);
    true
}

pub(super) fn delete(tx: &Write<'_>, ids: impl IntoIterator<Item = i64>) -> bool {
    let mut deleted = false;
    for id in ids {
        receipts::remove_all(tx, id);
        deliveries::remove_all(tx, id);
        deleted |= tx.remove(&KeptWriter::new(), &alert_key(id));
    }
    deleted
}

#[cfg(any(test, feature = "test-support"))]
mod seeded;
#[cfg(any(test, feature = "test-support"))]
pub use seeded::Seeded;

#[cfg(test)]
mod tests;
