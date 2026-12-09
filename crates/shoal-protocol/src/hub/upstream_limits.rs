//! The upstream limits a hub's machines share by key: the limit each machine
//! met, the lift it found and the probe it sent.
//! [Upstream limits](../../../../docs/design/hub.md#upstream-limits) says how
//! the hub carries them.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_states::states;

use crate::executions::{ServiceLimit, UpstreamAccount, UpstreamApi};
use crate::time::UnixTime;

/// What a shared limit belongs to: the upstream and account of a proxy that
/// sends its own key, and the model its requests named.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
pub struct SharedKey {
    pub account: UpstreamAccount,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// What a machine reports of its upstream limits, which replaces what it
/// reported before.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LimitsReport {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<KeyReport>,
}

/// What a machine reports of one key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeyReport {
    pub key: SharedKey,
    /// The limit its proxies met last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<ReportedLimit>,
    /// The last lift it found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lift: Option<ReportedLift>,
    /// When it last probed the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probed: Option<UnixTime>,
}

/// A limit a machine's proxy met.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReportedLimit {
    pub limit: ServiceLimit,
    /// When it lifts: the reset the upstream named, or else the machine's
    /// fixed wait.
    pub until: UnixTime,
    /// When the machine's daemon heard of it, by its clock.
    pub reported: UnixTime,
    /// The API the refused request spoke.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<UpstreamApi>,
}

/// A lift a machine found: a request of the key got an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReportedLift {
    /// When the answer came, by the machine's clock.
    pub at: UnixTime,
    pub by: LiftedBy,
}

states!(
    /// What found a lift.
    LiftedBy {
        /// The daemon's probe got an answer.
        Probe => "probe",
        /// A running agent's request got an answer.
        Answer => "answer",
    }
);

/// What the hub tells a member of the other machines' upstream limits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LimitNews {
    /// Every other machine's report, which replaces what the member had, as
    /// the stream opens.
    Whole(Vec<MachineLimits>),
    /// What a machine reports now, which replaces what the hub told of it
    /// before.
    Machine(MachineLimits),
    /// The link of `machine` ended, the hub revoked it, or it left, so its
    /// reports go.
    Dropped { machine: MemberId },
}

/// What a machine reports of its upstream limits, as the hub passes it on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MachineLimits {
    pub machine: MemberId,
    /// The machine's name, which logs and `held_by` show.
    pub name: String,
    pub report: LimitsReport,
}
