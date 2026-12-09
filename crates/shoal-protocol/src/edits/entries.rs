use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;

use super::{Edit, EditKind};
use crate::threads::ThreadSpace;

/// Most bytes a thread's edit entries take as JSON, so the thread still fits
/// one response however much work it holds.
pub const MAX_ENTRIES_BYTES: usize = 8 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EditEntry {
    pub at: crate::time::UnixTime,
    pub space: ThreadSpace,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution: Option<ExecutionId>,
    /// The numbers of its edits in that space, as ranges from the first
    /// to the last.
    pub numbers: Vec<[u32; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<EntryFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more: Option<MoreFiles>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EntryFile {
    pub path: String,
    pub kind: EditKind,
    pub added: u32,
    pub removed: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MoreFiles {
    pub files: u32,
    pub added: u64,
    pub removed: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counted {
    pub number: u32,
    pub space: ThreadSpace,
    pub kind: EditKind,
    pub made_at: crate::time::UnixTime,
    pub turn: Option<i64>,
    pub execution: Option<ExecutionId>,
    pub path: String,
    pub added: u32,
    pub removed: u32,
}

impl From<&Edit> for Counted {
    fn from(edit: &Edit) -> Self {
        Self {
            number: edit.number,
            space: edit.space.clone(),
            kind: edit.kind,
            made_at: edit.made_at,
            turn: edit.turn,
            execution: edit.execution.clone(),
            path: edit.latest.path.clone(),
            added: edit.added,
            removed: edit.removed,
        }
    }
}

impl EditEntry {
    fn of(edit: &Counted) -> Self {
        let mut entry = Self {
            at: edit.made_at,
            space: edit.space.clone(),
            turn: edit.turn,
            execution: edit.execution.clone(),
            numbers: Vec::new(),
            files: Vec::new(),
            more: None,
        };
        entry.take(edit);
        entry
    }

    fn take(&mut self, edit: &Counted) {
        self.number(edit.number);
        let path = &edit.path;
        let file = match self.files.iter().position(|file| file.path == *path) {
            Some(at) => &mut self.files[at],
            None => {
                self.files.push(EntryFile {
                    path: path.clone(),
                    kind: edit.kind,
                    added: 0,
                    removed: 0,
                });
                self.files.last_mut().expect("a file was just added")
            }
        };
        file.added += edit.added;
        file.removed += edit.removed;
    }

    fn number(&mut self, number: u32) {
        match self.numbers.last_mut() {
            Some([_, last]) if *last + 1 == number => *last = number,
            _ => self.numbers.push([number, number]),
        }
    }

    fn holds(&self, edit: &Counted) -> bool {
        self.space.id == edit.space.id && self.turn == edit.turn && self.execution == edit.execution
    }

    fn sum_up(&mut self) {
        let more = self.more.get_or_insert_with(MoreFiles::default);
        for file in self
            .files
            .drain(..)
            .filter(|file| file.kind == EditKind::Text)
        {
            more.files += 1;
            more.added += u64::from(file.added);
            more.removed += u64::from(file.removed);
        }
    }

    fn merge(&mut self, mut later: Self) {
        later.sum_up();
        self.sum_up();
        for [first, last] in later.numbers {
            match self.numbers.last_mut() {
                Some([_, end]) if *end + 1 == first => *end = last,
                _ => self.numbers.push([first, last]),
            }
        }
        let (more, taken) = (self.more.get_or_insert_with(MoreFiles::default), later.more);
        let taken = taken.unwrap_or_default();
        more.files += taken.files;
        more.added += taken.added;
        more.removed += taken.removed;
        if self.space.id != later.space.id {
            (self.turn, self.execution) = (None, None);
        }
    }

    pub fn numbers_text(&self) -> String {
        let ranges = self
            .numbers
            .iter()
            .map(|[first, last]| match first == last {
                true => first.to_string(),
                false => format!("{first}–{last}"),
            });
        ranges.collect::<Vec<_>>().join(", ")
    }
}

/// The edit entries of `edits`, in the order they were made: one per
/// run of edits of the same space, turn and execution that no post made
/// at one of `posts` falls inside, so a history shows the work after a
/// post below it; within [`MAX_ENTRIES_BYTES`].
pub fn entries(
    edits: impl IntoIterator<Item = Counted>,
    posts: &[crate::time::UnixTime],
) -> Vec<EditEntry> {
    let mut entries: Vec<EditEntry> = Vec::new();
    let mut last = None;
    for edit in edits {
        let edit = &edit;
        let posted = |since: crate::time::UnixTime| {
            (posts.iter()).any(|post| since < *post && *post <= edit.made_at)
        };
        let continues = last.is_some_and(|since| !posted(since));
        last = Some(edit.made_at);
        match entries.last_mut() {
            Some(entry) if continues && entry.holds(edit) => entry.take(edit),
            _ => entries.push(EditEntry::of(edit)),
        }
    }
    within_budget(entries)
}

/// `entries` within [`MAX_ENTRIES_BYTES`]: the oldest first sum up their
/// files, then merge into the oldest, which keeps only the span of its
/// numbers once nothing else fits. Each entry's size is measured once and
/// again only when it changes.
fn within_budget(mut entries: Vec<EditEntry>) -> Vec<EditEntry> {
    let mut sizes: Vec<usize> = entries.iter().map(json_len).collect();
    // A list's brackets, and a comma between each two entries.
    let total = |sizes: &[usize]| sizes.iter().sum::<usize>() + sizes.len().max(1) + 1;
    let mut next = 0;
    while total(&sizes) > MAX_ENTRIES_BYTES && next < entries.len() {
        entries[next].sum_up();
        sizes[next] = json_len(&entries[next]);
        next += 1;
    }
    while total(&sizes) > MAX_ENTRIES_BYTES && entries.len() > 1 {
        let later = entries.remove(1);
        sizes.remove(1);
        entries[0].merge(later);
        sizes[0] = json_len(&entries[0]);
    }
    if total(&sizes) > MAX_ENTRIES_BYTES
        && let Some(entry) = entries.first_mut()
        && let (Some([first, _]), Some([_, last])) = (entry.numbers.first(), entry.numbers.last())
    {
        entry.numbers = vec![[*first, *last]];
    }
    entries
}

fn json_len(entry: &EditEntry) -> usize {
    serde_json::to_vec(entry).map_or(usize::MAX / 2, |json| json.len())
}

#[cfg(test)]
mod tests;
