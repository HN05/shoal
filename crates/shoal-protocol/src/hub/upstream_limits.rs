use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_states::states;

use crate::executions::{ServiceLimit, UpstreamAccount, UpstreamApi};
use crate::time::UnixTime;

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeyReport {
    pub key: SharedKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<ReportedLimit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lift: Option<ReportedLift>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probed: Option<UnixTime>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReportedLimit {
    pub limit: ServiceLimit,
    /// When it lifts: the reset the upstream named, or else the machine's
    /// fixed wait.
    pub until: UnixTime,
    /// When the machine's daemon heard of it, by its clock.
    pub reported: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<UpstreamApi>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReportedLift {
    /// When the answer came, by the machine's clock.
    pub at: UnixTime,
    pub by: LiftedBy,
}

states!(
    LiftedBy {
        Probe => "probe",
        Answer => "answer",
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LimitNews {
    /// Every other machine's report, which replaces what the member had, as
    /// the stream opens.
    Whole(Vec<MachineLimits>),
    /// What a machine reports now, which replaces what the hub told of it
    /// before.
    Machine(MachineLimits),
    Dropped {
        machine: MemberId,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MachineLimits {
    pub machine: MemberId,
    pub name: String,
    pub report: LimitsReport,
}
