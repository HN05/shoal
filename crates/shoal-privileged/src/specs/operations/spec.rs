//! The state of `specs/operations.qnt`, as its traces record it. A Quint sum
//! type is a `tag` with a `value`.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spec {
    pub steps: BTreeMap<String, Step>,
    pub left_to_caller: BTreeSet<String>,
    pub records: BTreeSet<String>,
    pub attempt: Attempt,
    pub target: BTreeMap<String, Target>,
    pub waiting: BTreeSet<String>,
    pub running: bool,
    pub restart_due: bool,
    pub permitted: bool,
    pub made: BTreeMap<String, i64>,
    pub foreign_removed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Step {
    Unknown,
    Planned,
    SettledDone,
    SettledRejected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Attempt {
    Idle,
    Recorded(String),
    Affected(String),
    Mismatched(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Target {
    Nothing,
    Ours,
    Foreign,
}
