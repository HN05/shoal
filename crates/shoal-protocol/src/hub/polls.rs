//! The polls of linked items that a hub's machines share: what each machine
//! follows and polls, and the reads they share through the hub.
//! [Shared polls](../../../../docs/design/links.md#shared-polls) says how the
//! machines take turns reading.
use std::{collections::BTreeMap, time::Duration};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::{items::link::LinkKind, updates::SnapshotState};
use shoal_ids::member_ids::MemberId;

use crate::time::UnixTime;

/// What a machine announces of its polls, which replaces what it announced
/// before.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PollsReport {
    /// The items its spaces follow.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub follows: Vec<Follow>,
    /// The forge hosts it polls items on for the others, as it names them
    /// in items' URLs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
}

/// An item a machine's spaces follow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Follow {
    /// The item's canonical URL.
    pub url: String,
    pub kind: LinkKind,
    /// The host of the forge that serves it.
    pub host: String,
    /// How often the machine wants it read, in seconds.
    pub interval_seconds: u64,
}

/// A machine's read of an item, which it shares with the machines that
/// follow the item or poll its forge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SharedRead {
    pub id: ReadId,
    /// The item's canonical URL.
    pub url: String,
    /// The release of Shoal that read it, since another release may read
    /// an item into another shape.
    pub version: String,
    /// How long before it was sent the read began, in milliseconds. Each
    /// machine measures it on its own clock, the hub adding how long it
    /// held the read, so the receiver counts it back from when it received
    /// it however the machines' clocks differ.
    pub age_millis: u64,
    pub outcome: ReadOutcome,
}

/// What names a read wherever it goes, so a machine that receives it again,
/// as when its link opens again, knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct ReadId(#[schemars(with = "String")] uuid::Uuid);

impl ReadId {
    /// The name of a read made now.
    pub fn new() -> Self {
        Self(uuid::Uuid::new_v4())
    }

    /// The read named by `id`, as a test names one.
    pub const fn from_u128(id: u128) -> Self {
        Self(uuid::Uuid::from_u128(id))
    }
}

impl Default for ReadId {
    fn default() -> Self {
        Self::new()
    }
}

impl SharedRead {
    /// The read, sent `held` after it was received.
    pub fn held(mut self, held: Duration) -> Self {
        let held = u64::try_from(held.as_millis()).unwrap_or(u64::MAX);
        self.age_millis = self.age_millis.saturating_add(held);
        self
    }

    /// When the read began, by the clock of a machine that received it at
    /// `received_at`. Each machine ages a read until it sends it, but no
    /// clock measures its transit between them, so the read counts as begun
    /// [`LINK_TRANSIT`] earlier still, and the age rounds up to whole
    /// seconds.
    pub fn began(&self, received_at: UnixTime) -> UnixTime {
        let transit = u64::try_from(LINK_TRANSIT.as_millis()).unwrap_or(u64::MAX);
        let age = self.age_millis.saturating_add(transit);
        received_at - Duration::from_secs(age.div_ceil(1000))
    }
}

/// How long a shared read's way from its reader to a machine may take
/// between the machines, where neither measures it. A link slower than
/// this makes a read look newer than it is.
pub const LINK_TRANSIT: Duration = Duration::from_secs(2);

impl PollNews {
    /// The news, written `held` after the hub took it.
    pub fn held(self, held: Duration) -> Self {
        match self {
            Self::Read { machine, read } => Self::Read {
                machine,
                read: read.held(held),
            },
            roster => roster,
        }
    }
}

/// What a shared read found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReadOutcome {
    /// The whole item: its activity snapshot as the reader's release
    /// records it, and its state, which the record keeps apart.
    Read {
        snapshot: serde_json::Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<SnapshotState>,
    },
    /// The read failed, or read only part of the item, so the next poller
    /// takes it over. It names each source it could not read with its
    /// error, which a follower reports as its own lookup's.
    Failed { errors: BTreeMap<String, String> },
}

/// The polls a machine announced, as the hub tells the others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MachinePolls {
    pub machine: MemberId,
    pub report: PollsReport,
}

/// What the hub writes on the stream a machine follows the shared polls on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PollNews {
    /// Every connected machine's polls, which replace what the machine had:
    /// as the stream opens, and whenever a machine announces or leaves.
    Roster(Vec<MachinePolls>),
    /// A read that `machine` shared of an item the follower follows or
    /// whose forge it polls.
    Read { machine: MemberId, read: SharedRead },
}

#[cfg(test)]
mod tests;
