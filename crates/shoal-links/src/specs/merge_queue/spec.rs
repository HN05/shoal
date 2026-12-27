//! A Quint sum type is a `tag` with a `value`.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spec {
    pub forge: Forge,
    pub decisions: BTreeMap<String, Decision>,
    pub pushed_failed: bool,
    pub touched_unread: bool,
    pub blamed_wrongly: bool,
    pub cancelled_batch_run: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Forge {
    pub history: Vec<Commit>,
    pub heads: BTreeMap<i64, i64>,
    pub labels: BTreeMap<i64, Label>,
    pub pr_states: BTreeMap<i64, PrState>,
    pub checks: BTreeMap<i64, Checks>,
    pub clock: i64,
    pub queue: Queue,
    pub passed: BTreeSet<Commit>,
    pub failed: BTreeSet<Commit>,
    pub unread: BTreeSet<i64>,
    pub runs: BTreeSet<Run>,
    pub newest_run: i64,
    pub cancelled: BTreeSet<Run>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Run {
    pub id: i64,
    pub tip: Commit,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Commit {
    pub base: i64,
    pub prs: Vec<PrHead>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PrHead {
    pub pr: i64,
    pub head: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Label {
    Unlabelled,
    Labelled(LabelAt),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelAt {
    pub at: i64,
    pub head: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum PrState {
    Open,
    Merged(Commit),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Checks {
    Pending,
    Passed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queue {
    pub branch: Branch,
    pub record: Record,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Branch {
    NoBranch,
    At(Commit),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Record {
    NoRecord,
    Recorded(RecordOf),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordOf {
    pub tip: Commit,
    pub base: i64,
    pub prs: Vec<PrHead>,
    pub landing: bool,
    pub after: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Reason {
    HeadMoved,
    OwnChecksFailed,
    CandidateFailed(Commit),
    EarlierHeadLanded(Commit),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Step {
    Wait,
    RemoveLabel(Removal),
    Unlabel(i64),
    Start(Commit),
    Replace(Commit),
    Land(Landing),
    MarkMerged(Merge),
    DeleteQueueBranch,
    CancelRuns(BTreeSet<i64>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Removal {
    pub pr: i64,
    pub reason: Reason,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Landing {
    pub base: Commit,
    pub tip: Commit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Merge {
    pub pr: i64,
    pub commit: Commit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Decision {
    Idle,
    Decided(Taken),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taken {
    pub step: Step,
    pub read: Queue,
}
