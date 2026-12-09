use std::{collections::BTreeMap, ops::Range, path::PathBuf};

use agent_sessions::{Event, Page};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What tells a session file apart from one its tool wrote anew at the same
/// path, replaced or truncated and written again in place. A file that only
/// grows keeps it, so the bytes before its end, and a page of them, never
/// change under it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct FileIdentity {
    pub device: u64,
    pub inode: u64,
    /// When the file was created, in nanoseconds since the Unix epoch,
    /// where its file system tells it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<u64>,
    /// A digest of the file's first line, which a file written again in
    /// place changes while it keeps its inode.
    pub head: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EventsRead {
    pub identity: FileIdentity,
    pub to: u64,
}

/// Where a follow of a session's events starts each of its files: from
/// where `from` says the client read it to, when that is in the file's
/// last page and the file is the one it read; else at the start of that
/// page, whose earlier pages the client reads as [`SessionPage`]s.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EventsStart {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub from: BTreeMap<PathBuf, EventsRead>,
}

/// The events of the records of a followed session's file from `from` to
/// `to`, in file order. A file's events come in order. When `from` lies
/// past where its last events ended, the records between are those of
/// earlier pages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SessionEvents {
    pub file: PathBuf,
    pub identity: FileIdentity,
    pub from: u64,
    pub to: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reset: bool,
    #[schemars(with = "Vec<serde_json::Value>")]
    pub events: Vec<Event>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SessionPage {
    pub file: PathBuf,
    pub identity: FileIdentity,
    #[schemars(with = "u64")]
    pub page: Page,
    pub records: Range<u64>,
    #[schemars(with = "Vec<serde_json::Value>")]
    pub events: Vec<Event>,
}
