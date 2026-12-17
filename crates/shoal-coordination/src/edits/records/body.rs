//! The entry never changes; what changes about an edit later is its state
//! record's.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::edits::{EditAuthor, EditKind, Hunk};
use shoal_refs::CommitId;

use super::NewEdit;

shoal_store::stored_record! {
    pub(super) EntryRecord(StoredEntry) in log.edit;
    schema = crate::SCHEMA;
    samples = tests::samples();
}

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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredEdit {
    pub number: u32,
    pub author: EditAuthor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hunk: Option<Hunk>,
}

impl StoredEntry {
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

    pub(super) fn edits(&self) -> impl Iterator<Item = (&StoredFile, &StoredEdit)> {
        (self.files.iter()).flat_map(|file| file.edits.iter().map(move |edit| (file, edit)))
    }

    /// A tool call's edits are for the thread its agent worked for, except
    /// someone else's, which are for none, so an entry has at most one.
    pub(super) fn thread(&self) -> Option<i64> {
        self.edits().find_map(|(_, edit)| edit.thread)
    }

    pub(super) fn blobs(&self) -> Vec<String> {
        let mut blobs: Vec<String> = Vec::new();
        for blob in self.files.iter().filter_map(|file| file.blob.as_ref()) {
            if !blobs.contains(blob) {
                blobs.push(blob.clone());
            }
        }
        blobs
    }

    pub(super) fn header_thread(&self) -> Option<i64> {
        let thread = self.thread()?;
        (self.edits().all(|(_, edit)| edit.thread == Some(thread))).then_some(thread)
    }
}

/// A quarter of what a log body may hold, which leaves room for the call's
/// fields.
pub(super) const ENTRY_BYTES: usize = 16 << 20;

/// The most bytes MessagePack spends on an edit beside its path and lines:
/// its fields' names and values, its hunk's included, and those of a file
/// that holds it alone.
const EDIT_OVERHEAD: usize = 256;

/// The most bytes MessagePack spends on a line beside its text: the length
/// before it, which an empty line takes too.
const LINE_OVERHEAD: usize = 5;

/// An edit larger than `most` is a run alone.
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

/// Its path is counted as if its file held it alone.
fn bytes(edit: &NewEdit) -> usize {
    let lines = (edit.hunk.iter()).flat_map(|hunk| hunk.removed.iter().chain(&hunk.added));
    let lines: usize = lines.map(|line| LINE_OVERHEAD + line.len()).sum();
    EDIT_OVERHEAD + edit.path.len() + lines
}

impl StoredFile {
    fn holds(&self, new: &NewEdit) -> bool {
        self.path == new.path
            && self.kind == new.kind
            && self.blob == new.blob
            && self.size == new.size
    }
}

#[cfg(test)]
pub(super) mod tests;
