//! The state of `specs/rollouts.qnt`, as its traces record it. A Quint sum
//! type is a `tag` with a `value`.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// The spec's variables.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spec {
    pub recorded: bool,
    pub target: i64,
    pub schema_known: bool,
    pub stages: BTreeMap<String, Stage>,
    pub end: End,
    pub late: bool,
    pub connected: BTreeSet<String>,
    pub notices: BTreeMap<String, i64>,
    pub upgraded: BTreeMap<String, i64>,
    pub runs: BTreeMap<String, i64>,
    pub kept: BTreeMap<String, i64>,
    pub switching: BTreeMap<String, i64>,
    pub away: BTreeSet<String>,
    pub dark: BTreeSet<String>,
    pub switch_late: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Stage {
    Staging,
    Staged,
    Upgrade,
    Failed,
    WontFollow,
    CantRead,
    Runs,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum End {
    Running,
    Switching,
    Switched,
    Cancelled(String),
}
