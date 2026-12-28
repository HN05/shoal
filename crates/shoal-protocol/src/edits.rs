use std::{collections::BTreeSet, fmt, path::PathBuf, str::FromStr};

use anyhow::{Context as _, Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceNumber};
use shoal_refs::CommitId;
use shoal_states::states;

use crate::{
    code::{CodeAt, CodeState},
    item_numbers::ItemNumber,
    threads::ThreadSpace,
};

mod entries;
mod hunks;

pub use entries::{Counted, EditEntry, EntryFile, MAX_ENTRIES_BYTES, MoreFiles, entries};
pub use hunks::{Hunk, diff, header_start, split, unapply};

states!(
    EditAuthor {
        Agent => "agent",
        Mixed => "mixed",
        Others => "others",
    }
);

states!(
    EditKind {
        Text => "text",
        /// A file the repository marks `linguist-generated`.
        Generated => "generated",
        Binary => "binary",
        Large => "large",
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ToolEdit {
    Starts {
        call: String,
    },
    Ends {
        call: String,
    },
    /// `path` is absolute.
    Edited {
        path: PathBuf,
        hunks: Vec<Hunk>,
    },
}

/// What the daemon says of the files an edit tool is about to write.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CheckedWrites {
    /// The first the space may not edit.
    pub refused: Option<std::path::PathBuf>,
    /// The space's own worktree, where its agent has yet to move.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<std::path::PathBuf>,
}

/// What recording a tool call found that its agent is told about.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RecordedToolEdit {
    /// The edits Shoal cannot tell were the agent's.
    pub mixed: Vec<Edit>,
    /// What the worktree's snapshot newly left out since the agent was
    /// last told.
    #[serde(default, skip_serializing_if = "LeftOut::is_empty")]
    pub left_out: LeftOut,
}

/// The size above which a snapshot leaves an untracked file out: GitHub's
/// limit on a pushed file.
pub const MAX_SNAPSHOT_FILE_BYTES: u64 = 100 * 1024 * 1024;

/// The untracked files a snapshot of a worktree leaves out, by path from
/// its root.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LeftOut {
    /// Directories holding a cache tag, such as Cargo's target directories.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cache_dirs: Vec<String>,
    /// Files over [`MAX_SNAPSHOT_FILE_BYTES`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub large_files: Vec<String>,
}

impl LeftOut {
    pub fn is_empty(&self) -> bool {
        self.cache_dirs.is_empty() && self.large_files.is_empty()
    }

    /// Whether `path` is a file left out or lies in a directory left out.
    pub fn holds(&self, path: &str) -> bool {
        let inside = |dir: &String| {
            (path.strip_prefix(dir.as_str())).is_some_and(|rest| rest.starts_with('/'))
        };
        self.large_files.iter().any(|file| file == path) || self.cache_dirs.iter().any(inside)
    }

    /// The paths left out here that `earlier` does not list.
    pub fn since(&self, earlier: &Self) -> Self {
        let new = |now: &[String], before: &[String]| {
            (now.iter())
                .filter(|path| !before.contains(path))
                .cloned()
                .collect()
        };
        Self {
            cache_dirs: new(&self.cache_dirs, &earlier.cache_dirs),
            large_files: new(&self.large_files, &earlier.large_files),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Edit {
    pub number: u32,
    pub space: ThreadSpace,
    pub author: EditAuthor,
    pub kind: EditKind,
    pub made_at: crate::time::UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution: Option<ExecutionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ItemNumber>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<CommitId>,
    pub original: CodeAt,
    pub latest: CodeAt,
    pub state: CodeState,
    pub added: u32,
    pub removed: u32,
    /// In bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

impl Edit {
    pub fn has_hunk(&self) -> bool {
        self.kind == EditKind::Text
    }

    pub fn place(&self) -> String {
        match (self.kind, self.state) {
            (EditKind::Text, CodeState::Unchanged) => self.latest.to_string(),
            (EditKind::Text, state) => format!("{} ({state})", self.latest),
            (kind, _) => format!("{} ({kind})", self.latest.path),
        }
    }

    pub fn label(&self, own: Option<SpaceNumber>) -> String {
        match self.space.number {
            Some(space) if Some(space) != own => format!("{}.{}", space.get(), self.number),
            _ => self.number.to_string(),
        }
    }
}

/// Most bytes an edit's lines take in a reading of edits, as JSON
/// writes them, which keeps each edit to one page of it.
pub const MAX_DIFF_LEN: usize = 32 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EditDiff {
    #[serde(flatten)]
    pub edit: Edit,
    /// Counted from 0.
    pub before: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_lines: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_lines: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
}

impl EditDiff {
    pub fn patch(&self) -> Option<String> {
        let hunk = Hunk {
            before: self.before,
            lines: self.edit.latest.lines?,
            removed: self.removed_lines.clone(),
            added: self.added_lines.clone(),
        };
        let mut patch = hunk.header(self.edit.removed as usize, self.edit.added as usize);
        patch.push_str(&hunk.lines());
        if self.cut {
            patch.push_str("…\n");
        }
        Some(patch)
    }

    pub fn cut_to_snippet(self) -> Self {
        self.cut_to(crate::code::MAX_SNIPPET_LEN)
    }

    pub fn cut_to_page(self) -> Self {
        self.cut_to(MAX_DIFF_LEN)
    }

    fn cut_to(mut self, max: usize) -> Self {
        let mut left = max;
        let mut keep = |lines: &mut Vec<String>| {
            let kept = lines.iter().take_while(|line| {
                let len = serde_json::to_string(line).map_or(usize::MAX, |json| json.len());
                let fits = len <= left;
                left = left.saturating_sub(len);
                fits
            });
            let kept = kept.count();
            let cut = kept < lines.len();
            lines.truncate(kept);
            cut
        };
        let removed = keep(&mut self.removed_lines);
        let added = keep(&mut self.added_lines);
        self.cut = removed || added;
        self
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EditSize {
    pub files: usize,
    pub added: u64,
    pub removed: u64,
}

impl EditSize {
    pub fn of<'a>(edits: impl IntoIterator<Item = &'a Edit>) -> Self {
        let mut files = BTreeSet::new();
        let mut size = Self::default();
        for edit in edits.into_iter().filter(|edit| edit.has_hunk()) {
            files.insert((&edit.space.id, &edit.latest.path));
            size.added += u64::from(edit.added);
            size.removed += u64::from(edit.removed);
        }
        size.files = files.len();
        size
    }

    pub fn of_entries<'a>(entries: impl IntoIterator<Item = &'a EditEntry>) -> Self {
        let mut files = BTreeSet::new();
        let mut size = Self::default();
        for entry in entries {
            let text = entry
                .files
                .iter()
                .filter(|file| file.kind == EditKind::Text);
            for file in text {
                files.insert((&entry.space.id, &file.path));
                size.added += u64::from(file.added);
                size.removed += u64::from(file.removed);
            }
            if let Some(more) = &entry.more {
                size.files += more.files as usize;
                size.added += more.added;
                size.removed += more.removed;
            }
        }
        size.files += files.len();
        size
    }

    pub fn is_empty(&self) -> bool {
        self.files == 0
    }
}

impl fmt::Display for EditSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let files = match self.files {
            1 => "1 file".to_owned(),
            files => format!("{files} files"),
        };
        write!(f, "{files} changed, +{} −{}", self.added, self.removed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum EditNumber {
    Full(ItemNumber),
    Own(u32),
}

impl EditNumber {
    pub fn resolve(self, own: Option<SpaceNumber>) -> Result<(SpaceNumber, u32)> {
        match (self, own) {
            (Self::Full(number), _) => Ok((number.space, number.item)),
            (Self::Own(number), Some(space)) => Ok((space, number)),
            (Self::Own(number), None) => bail!(
                "edit {number} names no space outside one: name it as SPACE.NUMBER, such as 3.{number}"
            ),
        }
    }
}

impl fmt::Display for EditNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Full(number) => write!(f, "{}.{}", number.space.get(), number.item),
            Self::Own(number) => number.fmt(f),
        }
    }
}

impl FromStr for EditNumber {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let invalid =
            || format!("invalid edit {text}: expected NUMBER, or SPACE.NUMBER, such as 3.12");
        let positive = |part: &str| (part.parse::<u32>().ok()).filter(|number| *number > 0);
        if let Some((space, item)) = text.split_once('.') {
            let space = positive(space).with_context(invalid)?;
            let item = positive(item).with_context(invalid)?;
            return Ok(Self::Full(ItemNumber {
                space: SpaceNumber::new(space),
                item,
            }));
        }
        Ok(Self::Own(positive(text).with_context(invalid)?))
    }
}

#[cfg(test)]
mod tests;
