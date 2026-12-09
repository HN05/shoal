use std::{fmt, path::PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::CommitId;
use shoal_states::states;

use crate::threads::ThreadSpace;

mod lines;

pub use lines::{Followed, Lines, follow};

/// Longest snippet a reference keeps of its lines, in bytes, which keeps a
/// thread with several to one response.
pub const MAX_SNIPPET_LEN: usize = 2048;
pub const MAX_VERSIONED_LEN: usize = 1024 * 1024;

states!(
    CodeState {
        Unchanged => "unchanged",
        Changed => "changed",
        Outdated => "outdated",
    }
);

impl CodeState {
    pub fn then(self, next: Self) -> Self {
        let rank = |state| match state {
            Self::Unchanged => 0,
            Self::Changed => 1,
            Self::Outdated => 2,
        };
        if rank(next) > rank(self) { next } else { self }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NewCodeRef {
    /// A file or directory, by absolute path, in the worktree of a space
    /// the caller's scope reaches, which the reference names.
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<Lines>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contents: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CodeAt {
    /// The file or directory, relative to the worktree's root.
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<Lines>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<String>,
}

impl fmt::Display for CodeAt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.lines {
            Some(lines) => write!(f, "{}:{lines}", self.path),
            None => f.write_str(&self.path),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CodeRef {
    pub id: i64,
    pub space: ThreadSpace,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<CommitId>,
    pub original: CodeAt,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
    pub latest: CodeAt,
    pub state: CodeState,
}

impl CodeRef {
    pub fn place(&self) -> String {
        match self.state {
            CodeState::Unchanged => self.latest.to_string(),
            state => format!("{} ({state})", self.latest),
        }
    }

    pub fn snippet_lines(&self, indent: &str) -> String {
        let lines = self.snippet.iter().flat_map(|snippet| snippet.lines());
        (lines.map(|line| format!("\n{}", format!("{indent}{line}").trim_end()))).collect()
    }
}

pub fn kept_text(bytes: Vec<u8>) -> Option<String> {
    let text = String::from_utf8(bytes).ok()?;
    (text.len() <= MAX_VERSIONED_LEN && !text.contains('\0')).then_some(text)
}

pub fn snippet(text: &str, lines: Lines) -> String {
    let start = lines.start as usize;
    let count = (lines.end - lines.start) as usize;
    let mut snippet = String::new();
    for line in text.split_inclusive('\n').skip(start).take(count) {
        if snippet.len() + line.len() > MAX_SNIPPET_LEN {
            snippet.push_str("…\n");
            break;
        }
        snippet.push_str(line);
    }
    snippet.trim_end_matches('\n').to_owned()
}

#[cfg(test)]
mod tests;
