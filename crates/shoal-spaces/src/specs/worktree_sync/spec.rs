//! A Quint sum type is a `tag` with a `value`. The spec's history variables,
//! which only its invariants read, stay out.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spec {
    pub home_online: bool,
    pub home_seq: i64,
    pub home_disk: BTreeMap<String, i64>,
    pub home_files: BTreeMap<String, Synced>,
    pub taken: BTreeMap<String, BTreeMap<String, Taken>>,
    pub disk: BTreeMap<String, BTreeMap<String, i64>>,
    pub synced: BTreeMap<String, BTreeMap<String, Synced>>,
    pub seen: BTreeMap<String, i64>,
    pub held_back: BTreeMap<String, BTreeSet<String>>,
    pub round: BTreeMap<String, Round>,
    pub kept: BTreeMap<String, BTreeSet<i64>>,
    pub wait: Wait,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Synced {
    pub content: i64,
    pub version: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub content: i64,
    pub based_on: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Taken {
    pub change: Change,
    pub version: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Outcome {
    Applied(i64),
    SetAside(Synced),
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub seen: i64,
    pub held_back: BTreeSet<String>,
    pub changes: BTreeMap<String, Change>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Answer {
    pub seq: i64,
    pub outcomes: BTreeMap<String, Outcome>,
    pub updates: BTreeMap<String, Synced>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Stage {
    Idle,
    Asked,
    Answered,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Round {
    pub stage: Stage,
    pub request: Request,
    pub answer: Answer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Phase {
    NoWait,
    SourceRound,
    AwaitAck,
    Acked,
    Done,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wait {
    pub phase: Phase,
    pub source: String,
    pub dest: String,
    pub target: i64,
    pub saved: BTreeSet<i64>,
    pub conflict: bool,
    pub acked: BTreeSet<String>,
    pub not_applied: BTreeSet<String>,
}
