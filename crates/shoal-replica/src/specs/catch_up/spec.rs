//! The state of `specs/catch_up.qnt`, as its traces record it. A Quint sum
//! type is a `tag` with a `value`.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Spec {
    pub log: i64,
    pub sequence: i64,
    pub rows: BTreeMap<String, Row>,
    pub expired: BTreeMap<String, i64>,
    pub readable: BTreeMap<String, bool>,
    pub members: BTreeSet<String>,
    pub departed: BTreeSet<String>,
    pub reach: BTreeMap<String, Reach>,
    pub sent: BTreeMap<String, i64>,
    pub unread: BTreeSet<String>,
    pub now: i64,
    pub open: bool,
    pub losses: i64,
    pub requests: Vec<CatchUp>,
    pub news: Vec<News>,
    pub pending: bool,
    pub listed: Listing,
    pub sources: BTreeMap<String, Source>,
    pub replica: BTreeMap<String, i64>,
    pub outlines: BTreeMap<String, i64>,
    pub returned: BTreeMap<String, Cursor>,
    pub stored: BTreeMap<String, Stored>,
    pub restarts: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub kept: bool,
    pub value: i64,
    pub sequence: i64,
}

impl Row {
    pub const NONE: Self = Self {
        kept: false,
        value: 0,
        sequence: 0,
    };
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

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct CatchUp {
    pub machine: String,
    pub snapshot: bool,
    pub cursor: Cursor,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Delivery {
    pub machine: String,
    pub snapshot: bool,
    pub after: i64,
    pub cursor: Cursor,
    pub changed: bool,
    pub value: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listing {
    pub members: BTreeSet<String>,
    pub reach: BTreeMap<String, Reach>,
}

/// A listing as the hub sent it, with its log and the number of each
/// machine's row then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    pub listing: Listing,
    pub log: i64,
    pub through: BTreeMap<String, i64>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum News {
    Delivered(Delivery),
    Listed(Sent),
    Unreadable(String),
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub listed: bool,
    pub reach: Reach,
    pub cursor: Cursor,
    pub caught_up: bool,
    pub awaiting: bool,
    pub freshness: Freshness,
}

impl Source {
    pub const UNLISTED: Self = Self {
        listed: false,
        reach: Reach::Online,
        cursor: Cursor::NONE,
        caught_up: false,
        awaiting: false,
        freshness: Freshness::Unknown,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stored {
    pub held: bool,
    pub cursor: Cursor,
    pub value: i64,
    pub outline: i64,
    pub last_current: i64,
}

impl Stored {
    pub const NONE: Self = Self {
        held: false,
        cursor: Cursor::NONE,
        value: 0,
        outline: 0,
        last_current: 0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Reach {
    Online,
    Away(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Freshness {
    Unknown,
    Current,
    Stale(i64),
}
