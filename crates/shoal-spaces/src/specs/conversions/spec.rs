//! What the replay compares of the spec's state. A Quint sum type is a `tag`
//! with a `value`.
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Spec {
    pub s: Conversion,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Conversion {
    pub step: Step,
    pub pending: Pending,
    pub claim: Holder,
    pub agent: Run,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Step {
    NoConversion,
    ToWorkspace(WorkspaceStep),
    ToChat(HandoffStep),
    ToAgent(HandoffStep),
    ToDirectory(HandoffStep),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum WorkspaceStep {
    Creating,
    Preparing,
    Prepared,
    HandingOver,
    Undoing,
    Repairing,
    RestartingThere,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum HandoffStep {
    Waiting,
    HandingOff,
    Restarting,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    pub preparation: i64,
    pub hook_failed: bool,
    pub held: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Holder {
    Free,
    ConversionStep,
    MoveWorker,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Run {
    Working,
    Idle,
    Stopped,
    Queued,
    Away,
}
