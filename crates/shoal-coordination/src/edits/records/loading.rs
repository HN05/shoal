//! Reading edits: each indexed entry out of the log, its edits merged with
//! their state records, and named as the protocol shows them.
use std::collections::HashMap;

use anyhow::{Context as _, Result};
use rusqlite::{Connection, OptionalExtension as _};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::{
    code::{CodeAt, CodeState},
    edits::{Edit, EditAuthor, EditDiff, EditKind, Hunk},
    item_numbers::ItemNumber,
    threads::ThreadSpace,
};
use shoal_refs::CommitId;
use shoal_store::Read;
use shoal_store::log::{self, Sequence};

use super::body::{StoredEdit, StoredEntry, StoredFile};
use super::index::Indexed;
use super::states::{self, Stated};
use crate::time::UnixTime;

/// An edit as its entry recorded it, with what its state record changed.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::edits) struct Recorded {
    pub space: SpaceId,
    /// The entry that holds it.
    pub sequence: Sequence,
    pub made_at: UnixTime,
    pub turn: Option<i64>,
    pub execution: Option<ExecutionId>,
    pub commit: Option<CommitId>,
    pub kind: EditKind,
    pub size: Option<u64>,
    pub number: u32,
    pub author: EditAuthor,
    /// The record ID of the thread it is for.
    pub thread: Option<i64>,
    pub hunk: Option<Hunk>,
    pub original: CodeAt,
    pub latest: CodeAt,
    pub state: CodeState,
}

impl Recorded {
    /// What its state record keeps: the thread it is for and the rest.
    pub(super) fn stated(&self) -> Stated {
        Stated {
            thread: self.thread,
            author: self.author,
            latest: self.latest.clone(),
            state: self.state,
        }
    }

    /// The edit as the protocol shows it, its space and thread named by
    /// `names`.
    pub(super) fn edit(&self, names: &mut Names<'_>) -> Result<Edit> {
        let hunk = self.hunk.as_ref();
        Ok(Edit {
            number: self.number,
            space: names.space(&self.space)?,
            author: self.author,
            kind: self.kind,
            made_at: self.made_at,
            turn: self.turn,
            execution: self.execution.clone(),
            thread: names.thread(self.thread)?,
            commit: self.commit.clone(),
            original: self.original.clone(),
            latest: self.latest.clone(),
            state: self.state,
            added: hunk.map_or(0, |hunk| hunk.added.len() as u32),
            removed: hunk.map_or(0, |hunk| hunk.removed.len() as u32),
            size: self.size,
        })
    }

    /// The edit with its lines, as the protocol shows it.
    pub(super) fn diff(&self, names: &mut Names<'_>) -> Result<EditDiff> {
        let hunk = self.hunk.as_ref();
        Ok(EditDiff {
            edit: self.edit(names)?,
            before: hunk.map_or(0, |hunk| hunk.before),
            removed_lines: hunk.map(|hunk| hunk.removed.clone()).unwrap_or_default(),
            added_lines: hunk.map(|hunk| hunk.added.clone()).unwrap_or_default(),
            cut: false,
        })
    }
}

/// An entry read out of the log, with its index row.
pub(super) struct Loaded {
    pub indexed: Indexed,
    pub at: UnixTime,
    pub body: StoredEntry,
}

impl Loaded {
    /// Its edits, each merged with its state record in `stated`, by
    /// number. One without a record is for the thread it was recorded
    /// for while the index keeps that thread, which it drops once the
    /// thread is gone.
    pub(super) fn recorded(&self, stated: &HashMap<u32, Stated>) -> Vec<Recorded> {
        (self.body.edits())
            .map(|(file, edit)| self.merged(file, edit, stated.get(&edit.number)))
            .collect()
    }

    fn merged(&self, file: &StoredFile, edit: &StoredEdit, stated: Option<&Stated>) -> Recorded {
        let original = CodeAt {
            path: file.path.clone(),
            lines: edit.hunk.as_ref().map(|hunk| hunk.lines),
            blob: file.blob.clone(),
        };
        let recorded_thread = edit
            .thread
            .filter(|thread| self.indexed.thread == Some(*thread));
        let (author, thread, latest, state) = match stated {
            Some(stated) => (
                stated.author,
                stated.thread,
                stated.latest.clone(),
                stated.state,
            ),
            None => (
                edit.author,
                recorded_thread,
                original.clone(),
                CodeState::Unchanged,
            ),
        };
        Recorded {
            space: self.indexed.space.clone(),
            sequence: self.indexed.sequence,
            made_at: self.at,
            turn: self.body.turn,
            execution: self.body.execution.clone(),
            commit: self.body.commit.clone(),
            kind: file.kind,
            size: file.size,
            number: edit.number,
            author,
            thread,
            hunk: edit.hunk.clone(),
            original,
            latest,
            state,
        }
    }
}

/// The edits of the entries `indexed`, in sequence and then number
/// order, merged with their state records. An entry the log no longer
/// keeps is left out: a read of the log beside the store's thread may
/// begin after expiry removed an entry that `state`, published before it,
/// still indexes.
pub(super) fn load(read: &Read<'_>, indexed: Vec<Indexed>) -> Result<Vec<Recorded>> {
    let sequences: Vec<Sequence> = indexed.iter().map(|entry| entry.sequence).collect();
    let mut bodies: HashMap<Sequence, (UnixTime, StoredEntry)> = HashMap::new();
    for entry in log::entries_at(read, &sequences)? {
        let body = (entry.body.as_ref())
            .with_context(|| format!("edit entry {} has no body", entry.header.sequence))?
            .decode()?;
        bodies.insert(entry.header.sequence, (entry.header.at, body));
    }
    let mut recorded = Vec::new();
    for indexed in indexed {
        let Some((at, body)) = bodies.remove(&indexed.sequence) else {
            continue;
        };
        let stated = states::of_entry(read.state(), &indexed);
        let loaded = Loaded { indexed, at, body };
        recorded.extend(loaded.recorded(&stated));
    }
    recorded.sort_by_key(|edit| (edit.sequence, edit.number));
    Ok(recorded)
}

/// The names of the spaces and threads of edits, each read once.
pub(in crate::edits) struct Names<'a> {
    db: &'a Connection,
    spaces: HashMap<SpaceId, ThreadSpace>,
    threads: HashMap<i64, Option<ItemNumber>>,
}

impl<'a> Names<'a> {
    pub(super) fn new(db: &'a Connection) -> Self {
        Self {
            db,
            spaces: HashMap::new(),
            threads: HashMap::new(),
        }
    }

    /// The space `id` as its record names it while this machine has it,
    /// else by the name its removal recorded while the journal keeps it.
    fn space(&mut self, id: &SpaceId) -> Result<ThreadSpace> {
        if let Some(named) = self.spaces.get(id) {
            return Ok(named.clone());
        }
        let mut named = crate::threads::thread_space(self.db, id)?;
        if named.name.is_none() {
            let removal = shoal_daemon_base::events::removal(self.db, id)?;
            named.name = removal.map(|removal| removal.name);
        }
        self.spaces.insert(id.clone(), named.clone());
        Ok(named)
    }

    /// The thread whose record ID is `id` by its number, while it has one.
    fn thread(&mut self, id: Option<i64>) -> Result<Option<ItemNumber>> {
        let Some(id) = id else {
            return Ok(None);
        };
        if let Some(number) = self.threads.get(&id) {
            return Ok(*number);
        }
        let numbered: Option<(Option<_>, Option<u32>)> = (self.db)
            .prepare_cached("SELECT space_number,number FROM threads WHERE id=?1")?
            .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        let number = match numbered {
            Some((Some(space), Some(item))) => Some(ItemNumber { space, item }),
            _ => None,
        };
        self.threads.insert(id, number);
        Ok(number)
    }
}

#[cfg(test)]
mod tests;
