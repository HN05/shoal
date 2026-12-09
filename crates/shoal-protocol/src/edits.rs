//! The edits Shoal records as agents edit their worktrees: who made each,
//! and the thread it was for.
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
    /// Who made an edit.
    EditAuthor {
        /// The space's agent, through one of its tools.
        Agent => "agent",
        /// A command of the agent's that someone else changed the same file
        /// during, so either may have made it.
        Mixed => "mixed",
        /// Someone else: the user, a formatter or a server, between the
        /// agent's tool calls.
        Others => "others",
    }
);

states!(
    /// What an edit's file is, which decides whether it has hunks.
    EditKind {
        /// A text file, whose edit is a hunk.
        Text => "text",
        /// A file the repository marks `linguist-generated`.
        Generated => "generated",
        Binary => "binary",
        /// A file over [`crate::code::MAX_VERSIONED_LEN`].
        Large => "large",
    }
);

/// What an agent's hook reports about a tool call that edits files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ToolEdit {
    /// A tool that may edit any file, such as a shell command, starts:
    /// Shoal snapshots the worktree before it.
    Starts { call: String },
    /// That tool ended: what changed since the snapshot is its edit.
    Ends { call: String },
    /// An edit tool changed the file at `path`, by absolute path, as
    /// `hunks` say.
    Edited { path: PathBuf, hunks: Vec<Hunk> },
}

/// An edit Shoal recorded: a hunk of one file in a space's worktree,
/// numbered in that space's own sequence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Edit {
    pub number: u32,
    /// The space whose worktree it is in.
    pub space: ThreadSpace,
    pub author: EditAuthor,
    pub kind: EditKind,
    pub made_at: crate::time::UnixTime,
    /// The turn of the space's agent that made it, as the space counts
    /// them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<i64>,
    /// The agent's execution, while Shoal tracks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution: Option<ExecutionId>,
    /// The thread it is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ItemNumber>,
    /// The worktree's HEAD when it was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<CommitId>,
    /// Where its lines were in the version it produced, which Shoal keeps;
    /// a file without hunks has no lines.
    pub original: CodeAt,
    /// Where Shoal last followed them to.
    pub latest: CodeAt,
    pub state: CodeState,
    pub added: u32,
    pub removed: u32,
    /// The size of a file without hunks, in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

impl Edit {
    /// Whether it counts in a thread's size and editors mark its lines: a
    /// edit of a text file.
    pub fn has_hunk(&self) -> bool {
        self.kind == EditKind::Text
    }

    /// Where it is now, with its state when its code changed since, and
    /// its kind for a file without hunks.
    pub fn place(&self) -> String {
        match (self.kind, self.state) {
            (EditKind::Text, CodeState::Unchanged) => self.latest.to_string(),
            (EditKind::Text, state) => format!("{} ({state})", self.latest),
            (kind, _) => format!("{} ({kind})", self.latest.path),
        }
    }

    /// Its number in the space it is in, as `S.N`, or `N` when that is
    /// `own`.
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

/// An edit with the lines it removed and added, which a diff shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EditDiff {
    #[serde(flatten)]
    pub edit: Edit,
    /// Where it started in the version before, counted from 0.
    pub before: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_lines: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_lines: Vec<String>,
    /// Whether its lines stop short of the edit's, as a post's do.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
}

impl EditDiff {
    /// Its hunk where Shoal last followed it to, as a unified diff without
    /// context shows it, marked where its lines stop short; none for a
    /// file without hunks.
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

    /// It with whole lines only up to
    /// [`MAX_SNIPPET_LEN`](crate::code::MAX_SNIPPET_LEN) bytes, removed
    /// ones first, as a post carries it; `diff --thread` shows the rest.
    pub fn cut_to_snippet(self) -> Self {
        self.cut_to(crate::code::MAX_SNIPPET_LEN)
    }

    /// It with whole lines only up to [`MAX_DIFF_LEN`] bytes as JSON
    /// writes them, so a reading of edits fits its pages.
    pub fn cut_to_page(self) -> Self {
        self.cut_to(MAX_DIFF_LEN)
    }

    /// It with whole lines only up to `max` bytes as JSON writes them,
    /// removed ones first, marked `cut` where they stop short.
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

/// The size of a set of edits: the files whose hunks they hold, and the
/// lines added and removed; files without hunks count in none.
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

    /// The size of the edits `entries` count; the files an entry sums up
    /// without naming them count as files of their own.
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
    /// `3 files changed, +40 −12`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let files = match self.files {
            1 => "1 file".to_owned(),
            files => format!("{files} files"),
        };
        write!(f, "{files} changed, +{} −{}", self.added, self.removed)
    }
}

/// An edit as a command names it: `S.N`, edit `N` of the space numbered
/// `S`, or a bare `N` of the caller's own space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum EditNumber {
    Full(ItemNumber),
    Own(u32),
}

impl EditNumber {
    /// The space it names, by number, else `own`, and its number there.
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
