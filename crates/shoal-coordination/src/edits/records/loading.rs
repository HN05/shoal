//! Reading edits: each indexed entry out of the log, its edits merged with
//! their state records, and named as the protocol shows them.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context as _, Result};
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
use crate::edits::destination::EditThread;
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
    pub thread: Option<EditThread>,
    pub hunk: Option<Hunk>,
    pub original: CodeAt,
    pub latest: CodeAt,
    pub state: CodeState,
}

impl Recorded {
    /// What its state record keeps: the thread it is for and the rest.
    pub(super) fn stated(&self) -> Stated {
        Stated {
            thread: self.thread.clone(),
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
            thread: match &self.thread {
                Some(EditThread::Remote(remote)) => Some(remote.number),
                Some(EditThread::Local(id)) => names.thread(*id),
                None => None,
            },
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
                stated.thread.clone(),
                stated.latest.clone(),
                stated.state,
            ),
            None => (
                edit.author,
                recorded_thread.map(EditThread::Local),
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
    load_with(read, indexed, &mut FromLog)
}

/// [`load`], with the entries' bodies from `bodies`.
pub(super) fn load_with(
    read: &Read<'_>,
    indexed: Vec<Indexed>,
    bodies: &mut dyn Bodies,
) -> Result<Vec<Recorded>> {
    let sequences: Vec<Sequence> = indexed.iter().map(|entry| entry.sequence).collect();
    let mut bodies = bodies.read(read, &sequences)?;
    let mut recorded = Vec::new();
    for indexed in indexed {
        let Some(body) = bodies.remove(&indexed.sequence) else {
            continue;
        };
        let stated = states::of_entry(read.state(), &indexed);
        let (at, body) = Arc::unwrap_or_clone(body.0);
        let loaded = Loaded { indexed, at, body };
        recorded.extend(loaded.recorded(&stated));
    }
    recorded.sort_by_key(|edit| (edit.sequence, edit.number));
    Ok(recorded)
}

/// An edit entry's time and body, which never change once appended.
#[derive(Clone)]
pub(crate) struct Body(Arc<(UnixTime, StoredEntry)>);

/// Where a read of edits takes the bodies of their entries from.
pub(crate) trait Bodies {
    /// The bodies of the entries `sequences` that the log keeps.
    fn read(&mut self, read: &Read<'_>, sequences: &[Sequence]) -> Result<HashMap<Sequence, Body>>;
}

/// Each body read out of the log.
pub(crate) struct FromLog;

impl Bodies for FromLog {
    fn read(&mut self, read: &Read<'_>, sequences: &[Sequence]) -> Result<HashMap<Sequence, Body>> {
        let mut bodies = HashMap::new();
        for entry in log::entries_at(read, sequences)? {
            let body = (entry.body.as_ref())
                .with_context(|| format!("edit entry {} has no body", entry.header.sequence))?
                .decode()?;
            bodies.insert(
                entry.header.sequence,
                Body(Arc::new((entry.header.at, body))),
            );
        }
        Ok(bodies)
    }
}

/// The bodies of the edit entries a reader read before, which it keeps
/// since entries never change, so it reads each out of the log once. It
/// keeps only those its last read used.
#[derive(Default)]
pub struct EditBodies {
    kept: HashMap<Sequence, Body>,
    used: HashSet<Sequence>,
}

impl EditBodies {
    /// Keep only the bodies read since the last call.
    pub fn keep_used(&mut self) {
        let used = std::mem::take(&mut self.used);
        self.kept.retain(|sequence, _| used.contains(sequence));
    }
}

impl Bodies for EditBodies {
    fn read(&mut self, read: &Read<'_>, sequences: &[Sequence]) -> Result<HashMap<Sequence, Body>> {
        let missing: Vec<Sequence> = (sequences.iter())
            .filter(|sequence| !self.kept.contains_key(sequence))
            .copied()
            .collect();
        if !missing.is_empty() {
            self.kept.extend(FromLog.read(read, &missing)?);
        }
        self.used.extend(sequences.iter().copied());
        Ok((sequences.iter())
            .filter_map(|sequence| Some((*sequence, self.kept.get(sequence)?.clone())))
            .collect())
    }
}

/// The names of the spaces and threads of edits, each read once.
pub(in crate::edits) struct Names<'a> {
    db: &'a Read<'a>,
    spaces: HashMap<SpaceId, ThreadSpace>,
    threads: HashMap<i64, Option<ItemNumber>>,
}

impl<'a> Names<'a> {
    pub(super) fn new(db: &'a Read<'a>) -> Self {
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
    fn thread(&mut self, id: i64) -> Option<ItemNumber> {
        if let Some(number) = self.threads.get(&id) {
            return *number;
        }
        let numbered = shoal_store::thread_numbers::get(self.db.state(), id);
        let number = numbered.and_then(|numbered| {
            Some(ItemNumber {
                space: numbered.space_number?,
                item: numbered.number,
            })
        });
        self.threads.insert(id, number);
        number
    }
}

#[cfg(test)]
mod tests;
