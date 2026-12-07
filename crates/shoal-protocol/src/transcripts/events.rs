//! A session's events as the daemon parses them from its files: a page of
//! a file's events.
use std::{ops::Range, path::PathBuf};

use agent_sessions::{Event, Page};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What tells a session file apart from one its tool wrote anew at the same
/// path. A file that only grows keeps it, so the bytes before its end, and
/// a page of them, never change under it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct FileIdentity {
    pub device: u64,
    pub inode: u64,
    /// When the file was created, in nanoseconds since the Unix epoch,
    /// where its file system tells it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<u64>,
}

/// The events of a page of a session's file, newest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SessionPage {
    pub file: PathBuf,
    pub identity: FileIdentity,
    #[schemars(with = "u64")]
    pub page: Page,
    /// Where the page's records lie in the file.
    pub records: Range<u64>,
    #[schemars(with = "Vec<serde_json::Value>")]
    pub events: Vec<Event>,
}
