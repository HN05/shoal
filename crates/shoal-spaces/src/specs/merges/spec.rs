//! The state of `specs/merges.qnt`, as its traces record it. A Quint sum
//! type is a `tag` with a `value`.
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Spec {
    pub recorded: Recorded,
    pub pushes: bool,
    pub planned: bool,
    pub cancelled: bool,
    pub resumed: bool,
    pub ending: Ending,
    pub working: bool,
    pub report: Report,
    pub stale: Report,
    pub landed: bool,
    pub merges: i64,
    pub published: bool,
    pub pushed: i64,
    pub faults: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Recorded {
    NoMerge,
    Merging,
    Pushing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Ending {
    NotEnded,
    Merged,
    Failed,
    Cancelled,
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
