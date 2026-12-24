use std::{collections::BTreeMap, time::Duration};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::{items::link::LinkKind, updates::SnapshotState};
use shoal_ids::member_ids::MemberId;
use shoal_refs::CommitId;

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
    /// What its own workspaces' reviews say of queued PRs, which the
    /// machines driving a queue that gates merges on reviews decide by;
    /// none until it has worked them out once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gates: Option<GateAnnouncement>,
}

/// A machine's verdicts on the queued PRs whose reviews it holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GateAnnouncement {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verdicts: Vec<GateVerdict>,
    /// The queues, each by its forge host and path, whose verdicts it
    /// could not work out at its last round.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<String>,
}

/// Whether reviews on one machine clear a PR's head for a merge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GateVerdict {
    /// The PR's URL.
    pub pr: String,
    pub head: CommitId,
    pub source: GateSource,
    pub cleared: bool,
}

/// Whose reviews a [`GateVerdict`] reads, as `shoal merge` asks them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GateSource {
    /// The workspace whose branch the PR merges.
    Owner,
    /// The top-level reviewer of a PR that no workspace owns there.
    Reviewer,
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
