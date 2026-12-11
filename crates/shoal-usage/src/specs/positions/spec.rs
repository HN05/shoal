//! The state of `specs/positions.qnt`, as its traces record it. A Quint sum
//! type is a `tag` with a `value`.
use serde::{Deserialize, Serialize};

/// The spec's variables.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Spec {
    pub runs: i64,
    pub reported: bool,
    pub started: i64,
    pub position: Position,
    pub reading: Taking,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub exists: bool,
    pub execution: i64,
    pub stage: Stage,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Taking {
    pub active: bool,
    pub execution: i64,
    pub finishes: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Stage {
    Reading,
    Ended,
    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Cause {
    TurnEnded,
    Exited,
    Started,
}
