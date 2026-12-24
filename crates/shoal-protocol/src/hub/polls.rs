use std::{collections::BTreeMap, time::Duration};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::{items::link::LinkKind, updates::SnapshotState};
use shoal_ids::member_ids::MemberId;

use crate::time::UnixTime;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PollsReport {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub follows: Vec<Follow>,
    /// The forge hosts it polls items on for the others, as it names them
    /// in items' URLs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    /// The repositories whose merge queue it may drive, each by its forge
    /// host and path, such as `forge.example/o/r`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queues: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Follow {
    pub url: String,
    pub kind: LinkKind,
    pub host: String,
    pub interval_seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SharedRead {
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

impl SharedRead {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MachinePolls {
    pub machine: MemberId,
    pub report: PollsReport,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PollNews {
    /// Every connected machine's polls, which replace what the machine had:
    /// as the stream opens, and whenever a machine announces or leaves.
    Roster(Vec<MachinePolls>),
    Read {
        machine: MemberId,
        read: SharedRead,
    },
}

#[cfg(test)]
mod tests;
