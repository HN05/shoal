//! A session's files, read as a follow delivers their bytes.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use crate::{
    Event, EventKind, Tool,
    files::{FileRead, Piece},
};

/// The events of one agent session's files, made as their bytes arrive.
pub struct Session {
    tool: Box<dyn Tool>,
    files: HashMap<PathBuf, FileRead>,
}

impl Session {
    /// A session of `tool`'s, read from the start.
    pub fn new(tool: impl Tool + 'static) -> Self {
        Self {
            tool: Box::new(tool),
            files: HashMap::new(),
        }
    }

    /// The events that `bytes` of `file`, from `offset`, complete. A record
    /// cut off at the end waits for the bytes that complete it. Bytes from
    /// offset 0 of a file it read before start that file over, as the
    /// follow sends a file its tool wrote anew: the events it made of the
    /// file before no longer hold.
    pub fn read(&mut self, file: &Path, offset: u64, bytes: &[u8]) -> Vec<Event> {
        let pieces = self.file(file, offset).take(offset, bytes);
        pieces
            .into_iter()
            .flat_map(|piece| self.events(file, piece))
            .collect()
    }

    /// Forget what it read of `file`, whose tool wrote it anew. A follow
    /// marks such a file's bytes as a reset, which may start past offset 0
    /// under a tail, so the app calls this before it reads them.
    pub fn start_over(&mut self, file: &Path) {
        self.tool.reset(file);
        self.files.remove(file);
    }

    /// What it read of `file`, started over when bytes from `offset` begin
    /// it anew.
    fn file(&mut self, file: &Path, offset: u64) -> &mut FileRead {
        let framing = self.tool.framing(file);
        if offset == 0 && self.files.get(file).is_some_and(FileRead::started) {
            self.start_over(file);
        }
        self.files
            .entry(file.to_owned())
            .or_insert_with(|| FileRead::new(framing))
    }

    fn events(&mut self, file: &Path, piece: Piece) -> Vec<Event> {
        let (timestamp, kinds) = match piece {
            Piece::Record(record) => {
                let record = self.tool.record(file, record);
                (record.timestamp, record.events)
            }
            Piece::Unreadable(line) => (None, vec![EventKind::Unreadable { line }]),
        };
        kinds
            .into_iter()
            .map(|kind| Event {
                file: file.to_owned(),
                timestamp: timestamp.clone(),
                kind,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
