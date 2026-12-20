//! A Quint sum type is a `tag` with a `value`.
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spec {
    pub recorded: Recorded,
    pub cancelled: bool,
    pub ending: Ending,
    pub request_pushing: bool,
    pub request_approved: bool,
    pub attempt: i64,
    pub working: bool,
    pub begun: bool,
    pub checking: bool,
    pub report: Report,
    pub report_from: i64,
    pub remote: Remote,
    pub approved_landed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Recorded {
    NoPush,
    Pushing,
    Deciding,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Ending {
    NotEnded,
    Decided,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Report {
    #[serde(rename = "NoReport")]
    Nothing,
    Pushed,
    Unpushed,
    StepFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Remote {
    Seen,
    Approved,
    Moved,
}
