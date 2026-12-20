//! A Quint sum type is a `tag` with a `value`.
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spec {
    pub recorded: Recorded,
    pub latest: bool,
    pub target_known: bool,
    pub cancelled: bool,
    pub resumed: bool,
    pub ending: Ending,
    pub working: bool,
    pub asked: bool,
    pub report: Report,
    pub reported_at: Recorded,
    pub main: Main,
    pub moves: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Recorded {
    NoUnmerge,
    Starting,
    Replaying,
    Moving,
    Finishing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Ending {
    NotEnded,
    Unmerged,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Report {
    #[serde(rename = "NoReport")]
    Nothing,
    Did,
    StepFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Main {
    AtTip,
    AtTarget,
    Elsewhere,
}
