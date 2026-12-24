//! A Quint sum type is a `tag` with a `value`.
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spec {
    pub recorded: Recorded,
    pub plan: Plan,
    pub cancelled: bool,
    pub failure: bool,
    pub resumed: bool,
    pub ending: Ending,
    pub working: bool,
    pub report: Report,
    pub reported_at: Recorded,
    pub stale: Report,
    pub pending: bool,
    pub ready: bool,
    pub linked: bool,
    pub hooks: i64,
    pub queued: i64,
    pub deferred: bool,
    pub gone: bool,
    pub removal: Removal,
    pub faults: i64,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub setup: bool,
    pub links: bool,
    pub hook: bool,
    pub queues: bool,
    pub waits: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Recorded {
    NoPreparation,
    Starting,
    Creating,
    SettingUp,
    Linking,
    RunningHook,
    Queuing,
    Deferring,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Ending {
    NotEnded,
    Prepared,
    Failed,
    Removed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Removal {
    #[serde(rename = "NoRemoval")]
    Nothing,
    Reserved,
    Deleted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Report {
    #[serde(rename = "NoReport")]
    Nothing,
    Began,
    Did,
    StepFailed,
}
