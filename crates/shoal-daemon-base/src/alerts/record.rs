//! The record of each alert this machine keeps: what it says, whoever
//! receives it. [`super::receipts`] keeps what each recipient did with it.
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
    /// An alert, by its number.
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

/// Each alert's place, which no two alerts share.
const BY_PLACE: Index<Kept> = Index {
    name: "by_place",
    key: |kept| Some(place_key(kept.seq)),
};

fn place_key(place: i64) -> Key {
    Key::new(place.to_string())
}

/// The key of the alert numbered `id`.
pub(super) fn alert_key(id: i64) -> Key {
    Key::new(id.to_string())
}

/// An alert as this machine keeps it: its number and place, when it was
/// recorded, who sent it, the space it names by ID and by name, what it
/// says, and the records of its files another machine keeps, which relayed
/// it.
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
    /// The entities its message references, by their whole selectors.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    references: Vec<Mention>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    relayed_files: Vec<StoredFile>,
    /// How machines share it, none for an alert this machine alone keeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shared: Option<Shared>,
}

/// How the machines that have an alert's recipients share it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum Shared {
    /// This machine numbers it, and sent it under `delivery` to other
    /// machines. `machines` may still have a recipient that has not read
    /// their copy, and `read_by` read those of the others.
    Sent {
        delivery: DeliveryId,
        machines: BTreeSet<MemberId>,
        read_by: Vec<AlertRecipient>,
    },
    /// A copy that came by `delivery` of an alert that `owner` numbers.
    Copy {
        owner: MemberId,
        delivery: DeliveryId,
    },
    /// Such a copy that nobody here has unread, as `owner` knows.
    ReturnedCopy { owner: MemberId },
}

/// The number and the place a new alert takes.
#[derive(Clone, Copy)]
pub(super) struct Placed {
    pub id: i64,
    pub seq: i64,
}

impl Kept {
    /// The record of `alert`, as `placed` places it, recorded now.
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

    /// It, as machines share it from the start.
    pub(super) fn shared(self, shared: Shared) -> Self {
        Self {
            shared: Some(shared),
            ..self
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

    /// The space that sent it, which it names; none for the user's and
    /// Shoal's.
    pub(super) fn sending_space(&self) -> Option<&SpaceId> {
        (self.sender == Sender::Space)
            .then_some(self.space_id.as_ref())
            .flatten()
    }

    /// Whether another machine numbers it, so this one neither reports its
    /// number to the hub nor holds it there.
    pub fn is_copy(&self) -> bool {
        self.owner().is_some()
    }

    /// The machine that numbers it, for a copy.
    pub fn owner(&self) -> Option<&MemberId> {
        match &self.shared {
            Some(Shared::Copy { owner, .. } | Shared::ReturnedCopy { owner }) => Some(owner),
            Some(Shared::Sent { .. }) | None => None,
        }
    }

    /// The machine that numbers it and the delivery it came by, for a copy
    /// whose return that machine awaits.
    pub fn awaited_copy(&self) -> Option<(&MemberId, &DeliveryId)> {
        match &self.shared {
            Some(Shared::Copy { owner, delivery }) => Some((owner, delivery)),
            Some(Shared::ReturnedCopy { .. } | Shared::Sent { .. }) | None => None,
        }
    }

    /// The delivery it went to other machines under, with those that may
    /// still have a recipient that has not read it; none for one that went
    /// to none.
    pub fn sent_elsewhere(&self) -> Option<(&DeliveryId, &BTreeSet<MemberId>)> {
        match &self.shared {
            Some(Shared::Sent {
                delivery, machines, ..
            }) => Some((delivery, machines)),
            Some(Shared::Copy { .. } | Shared::ReturnedCopy { .. }) | None => None,
        }
    }

    /// Its recipients on other machines that read it, as far as those
    /// machines said.
    pub fn read_elsewhere(&self) -> &[AlertRecipient] {
        match &self.shared {
            Some(Shared::Sent { read_by, .. }) => read_by,
            Some(Shared::Copy { .. } | Shared::ReturnedCopy { .. }) | None => &[],
        }
    }

    /// Whether another machine still goes by its number: one that may have a
    /// recipient that has not read it, or the owner that awaits this copy.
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

/// The alert numbered `id`.
pub fn get(state: &State, id: i64) -> Option<&Kept> {
    state.get::<KeptKind>(&alert_key(id))
}

/// The alert at `place` in the order this machine recorded alerts in, which
/// finds it whatever number a hub gave it since.
pub fn at_place(state: &State, place: i64) -> Option<&Kept> {
    state.find::<KeptKind>(&BY_PLACE, &place_key(place)).next()
}

/// Every alert this machine keeps, in the order it recorded them, whoever
/// receives each.
pub fn records(state: &State) -> Vec<&Kept> {
    let mut every: Vec<&Kept> = state.all::<KeptKind>().collect();
    every.sort_by_key(|kept| kept.seq);
    every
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

/// Delete the alerts `ids` for every recipient; whether there were any.
pub(super) fn delete(tx: &Write<'_>, ids: impl IntoIterator<Item = i64>) -> bool {
    let mut deleted = false;
    for id in ids {
        receipts::remove_all(tx, id);
        deliveries::remove_all(tx, id);
        deleted |= tx.remove(&KeptWriter::new(), &alert_key(id));
    }
    deleted
}

/// Alerts as the tests of the subsystems that read them seed them.
#[cfg(any(test, feature = "test-support"))]
mod seeded;
#[cfg(any(test, feature = "test-support"))]
pub use seeded::Seeded;

#[cfg(test)]
mod tests;
