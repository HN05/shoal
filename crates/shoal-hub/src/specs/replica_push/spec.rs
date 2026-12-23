//! The state of `specs/replica_push.qnt`, as its traces record it.
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spec {
    pub value: i64,
    pub log: i64,
    pub sequence: i64,
    pub restarts: i64,
    pub kept: Vec<Batch>,
    pub from: i64,
    pub wanted: bool,
    pub missing: bool,
    pub lags: i64,
    pub open: bool,
    pub losses: i64,
    pub held: Vec<Cursor>,
    pub started: bool,
    pub sent: Cursor,
    pub owed: bool,
    pub as_of: AsOf,
    pub pushes: Vec<Delivery>,
    pub row: i64,
    pub row_sequence: i64,
    pub pushed: Cursor,
    pub hub_sequence: i64,
    pub online: bool,
    pub caught: Caught,
    pub changes: i64,
    pub row_changes: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    pub log: i64,
    pub sequence: i64,
}

impl Cursor {
    pub const NONE: Self = Self {
        log: 0,
        sequence: 0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Batch {
    pub sequence: i64,
    pub value: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delivery {
    pub snapshot: bool,
    pub after: i64,
    pub cursor: Cursor,
    pub changed: bool,
    pub value: i64,
    pub first: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AsOf {
    pub whole: bool,
    pub value: i64,
}

impl AsOf {
    pub const NONE: Self = Self {
        whole: false,
        value: 0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Caught {
    pub taken: bool,
    pub row: i64,
}

impl Caught {
    pub const NOT: Self = Self {
        taken: false,
        row: 0,
    };
}
