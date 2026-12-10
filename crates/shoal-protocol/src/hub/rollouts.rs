use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;

use crate::time::UnixTime;

/// The hub's operation that brings its machines to `target`, as
/// `docs/design/hub.md` (Rollouts) describes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Rollout {
    /// The release the hub rolls out.
    pub target: String,
    /// The version of the state the target writes, once the hub's own
    /// stage read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<i64>,
    pub started_at: UnixTime,
    /// Each machine the stage counts, the hub's own first.
    pub machines: Vec<MachineStage>,
    /// How the stage ended; none while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<StageEnd>,
}

/// Where one machine stands in a rollout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MachineStage {
    pub member: MemberId,
    pub name: String,
    /// Whether it is the hub's own machine.
    pub hub: bool,
    pub stage: Stage,
}

/// What a machine reports of a rollout's release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub enum Stage {
    /// It has not reported yet: it downloads the release, or has yet to
    /// hear of it.
    Staging,
    /// The release is ready to install.
    Staged,
    /// Homebrew installed Shoal there, and it waits for the user to run
    /// `brew upgrade`, after which it counts as staged.
    Upgrade,
    /// Downloading or checking the release failed.
    Failed { error: String },
    /// It does not follow the hub's release, for the reason `why`.
    WontFollow { why: String },
    /// The release is older than the state it keeps, at version `state`.
    CantRead { state: i64 },
    /// It runs the release, as the hub saw once the switch brought its link
    /// back. Only the hub records it; no machine reports it.
    Runs,
}

impl Stage {
    /// Whether the machine has said all the stage waits for: an upgrade
    /// that Homebrew has yet to make is not.
    pub fn reported(&self) -> bool {
        !matches!(self, Self::Staging | Self::Upgrade)
    }
}

/// How a rollout's stage ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "end", rename_all = "snake_case")]
pub enum StageEnd {
    /// Every machine that follows reported, or the stage ran out of time,
    /// and the hub switches to the release.
    Switch,
    /// The hub runs the release since `at`, and waits for the machines
    /// that follow to run it too.
    Switched { at: UnixTime },
    /// The machine `member`, named `name`, reported `stage`, which keeps
    /// it from taking the release, so no machine switches.
    Cancelled {
        member: MemberId,
        name: String,
        stage: Stage,
    },
}
