use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spec {
    pub phase: Phase,
    pub stop_recorded: bool,
    pub wrapper: Wrapper,
    pub connected: bool,
    pub connection_stop: bool,
    pub stop_reached: bool,
    pub ended: End,
    pub unrecorded: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Phase {
    Running,
    Stopping,
    Finished,
    StoppingSurvivors,
    Verifying,
    Unknown,
    Gone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Wrapper {
    Runs,
    StopsCommand,
    Reported,
    Ended,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum End {
    NotEnded,
    Stopped,
    Exited,
}
