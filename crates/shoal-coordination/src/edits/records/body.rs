//! The body of an edit entry of the change log: what one tool call or
//! command recorded, once for the call and then by file. The entry never
//! changes; what changes about an edit later is its state record's.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::edits::{EditAuthor, EditKind, Hunk};
use shoal_refs::CommitId;

use super::NewEdit;

shoal_store::stored_record! {
    /// What one tool call or command recorded, as the body of its edit
    /// entry of the log keeps it.
    pub(super) EntryRecord(StoredEntry) in log.edit;
    schema = crate::SCHEMA;
    samples = tests::samples();
}

/// What an entry holds beside the space and time its header gives: the
/// turn and HEAD its edits were made at, then each file they changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution: Option<ExecutionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<CommitId>,
    pub files: Vec<StoredFile>,
}

/// A file an entry's edits changed, with the version they produced: a
/// text file's blob, or another file's size.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredFile {
    pub path: String,
    pub kind: EditKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<String>,
    pub edits: Vec<StoredEdit>,
}

/// An edit as it was recorded: its number in its space, who made it, the
/// thread it was for and its hunk. A file without hunks has one edit
/// without.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredEdit {
    pub number: u32,
    pub author: EditAuthor,
    /// The record ID of the thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hunk: Option<Hunk>,
}

impl StoredEntry {
    /// The entry of `edits`, numbered in order from `first`, the agent's
    /// and mixed ones for `thread`.
    pub(super) fn of(
        turn: Option<i64>,
        execution: Option<ExecutionId>,
        commit: Option<CommitId>,
        edits: &[NewEdit],
        first: u32,
        thread: Option<i64>,
    ) -> Self {
        let mut files: Vec<StoredFile> = Vec::new();
        for (number, new) in (first..).zip(edits) {
            let edit = StoredEdit {
                number,
                author: new.author,
                thread: thread.filter(|_| new.author != EditAuthor::Others),
                hunk: new.hunk.clone(),
            };
            match files.last_mut() {
                Some(file) if file.holds(new) => file.edits.push(edit),
                _ => files.push(StoredFile {
                    path: new.path.clone(),
                    kind: new.kind,
                    size: new.size,
                    blob: new.blob.clone(),
                    edits: vec![edit],
                }),
            }
        }
        Self {
            turn,
            execution,
            commit,
            files,
        }
    }

    /// Each edit, in number order, with its file.
    pub(super) fn edits(&self) -> impl Iterator<Item = (&StoredFile, &StoredEdit)> {
        (self.files.iter()).flat_map(|file| file.edits.iter().map(move |edit| (file, edit)))
    }

    /// The thread its edits were recorded for. A tool call's edits are
    /// for the thread its agent worked for, except someone else's, which
    /// are for none, so an entry has at most one.
    pub(super) fn thread(&self) -> Option<i64> {
        self.edits().find_map(|(_, edit)| edit.thread)
    }

    /// The thread its header names: the one every edit was recorded for.
    pub(super) fn header_thread(&self) -> Option<i64> {
        let thread = self.thread()?;
        (self.edits().all(|(_, edit)| edit.thread == Some(thread))).then_some(thread)
    }
}

/// The most bytes of paths and lines an entry holds: a quarter of what a
/// log body may hold, so its encoding stays inside that limit whatever
/// it adds.
pub(super) const ENTRY_BYTES: usize = 16 << 20;

/// `edits` in order, in runs that each hold at most `most` bytes of paths
/// and lines, one entry each. An edit larger than that is a run alone.
pub(super) fn parts(edits: &[NewEdit], most: usize) -> Vec<&[NewEdit]> {
    let mut parts = Vec::new();
    let (mut start, mut held) = (0, 0);
    for (index, edit) in edits.iter().enumerate() {
        let bytes = bytes(edit);
        if index > start && held + bytes > most {
            parts.push(&edits[start..index]);
            (start, held) = (index, 0);
        }
        held += bytes;
    }
    if start < edits.len() {
        parts.push(&edits[start..]);
    }
    parts
}

/// The bytes of the path and lines `edit` records.
fn bytes(edit: &NewEdit) -> usize {
    let lines = (edit.hunk.iter()).flat_map(|hunk| hunk.removed.iter().chain(&hunk.added));
    edit.path.len() + lines.map(String::len).sum::<usize>()
}

impl StoredFile {
    /// Whether `new` changed this file to the version it records.
    fn holds(&self, new: &NewEdit) -> bool {
        self.path == new.path
            && self.kind == new.kind
            && self.blob == new.blob
            && self.size == new.size
    }
}

#[cfg(test)]
pub(super) mod tests;
