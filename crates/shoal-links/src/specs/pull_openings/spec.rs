//! The state of `specs/pull_openings.qnt`, as its traces record it. A
//! Quint sum type is a `tag` with a `value`.
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spec {
    pub recorded: Recorded,
    pub push_held: bool,
    pub cancelled: bool,
    pub resumed: bool,
    pub ending: Ending,
    pub working: bool,
    pub begun: bool,
    pub report: Report,
    pub reported_at: Recorded,
    pub push_needs_approval: bool,
    pub pushed: bool,
    pub prs: i64,
    pub push_proposed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Recorded {
    NoOpening,
    Pushing,
    Opening,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Ending {
    NotEnded,
    Opened,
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
