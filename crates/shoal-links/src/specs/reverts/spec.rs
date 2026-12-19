//! The state of `specs/reverts.qnt`, as its traces record it. A Quint sum
//! type is a `tag` with a `value`.
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spec {
    pub recorded: Recorded,
    pub knows_workspace: bool,
    pub cancelled: bool,
    pub failure: bool,
    pub resumed: bool,
    pub ending: Ending,
    pub working: bool,
    pub report: Report,
    pub reported_at: Recorded,
    pub reverts_with_git: bool,
    pub workspaces: i64,
    pub commits: i64,
    pub prs: i64,
    pub done: bool,
    pub forge_revert_requests: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Recorded {
    NoRevert,
    Asking,
    Creating,
    Preparing,
    Reverting,
    Opening,
    Finishing,
    Removing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Ending {
    NotEnded,
    Opened,
    Failed,
    Unopened,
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
