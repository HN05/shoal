//! A session's files, read as a follow delivers their bytes.
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use crate::{
    Event, EventKind, Framing, Page, PageRecords, Tool,
    files::{FileRead, Line, split_lines},
    json::Json,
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
        let lines = self.file(file, offset).take(offset, bytes);
        lines
            .into_iter()
            .flat_map(|line| self.events(file, line))
            .collect()
    }

    /// Whether the records of `file` make events: a file its tool keeps
    /// apart, such as a large output, makes none.
    pub fn makes_events(&self, file: &Path) -> bool {
        self.tool.framing(file) != Framing::Ignored
    }

    /// Where the whole records it read of `file` end, which the start of a
    /// record cut off at the end of what it read marks; none for a file it
    /// has not read.
    pub fn whole_to(&self, file: &Path) -> Option<u64> {
        self.files.get(file).map(FileRead::whole_to)
    }

    /// The records of `page` of `file` in `bytes`, the file's from `at`:
    /// in a file of lines, those [`Page::records`] finds; in a document,
    /// all of it as page 0 once `bytes` reach its end, with `to_end`; none
    /// in a file that makes no events.
    pub fn page_records<'a>(
        &self,
        file: &Path,
        page: Page,
        (at, bytes): (u64, &'a [u8]),
        to_end: bool,
    ) -> Option<PageRecords<'a>> {
        let empty = PageRecords {
            at: page.start(),
            bytes: &[],
        };
        match self.tool.framing(file) {
            Framing::Lines => page.records(at, bytes, to_end),
            Framing::Document if page.0 == 0 && at == 0 => {
                to_end.then_some(PageRecords { at: 0, bytes })
            }
            Framing::Document | Framing::Ignored => Some(empty),
        }
    }

    /// Reads `records` of `file` for what they leave, such as the last
    /// usage told, and makes no events of them: the records before those a
    /// reader starts at, so that it tells nothing they told already.
    pub fn prime(&mut self, file: &Path, records: PageRecords) {
        self.read(file, records.at, records.bytes);
    }

    /// The events of the records `records`, which a page of `file` holds,
    /// newest first. Of the usages of one response, it keeps the latest in
    /// file order, as a follow's reader keeps it. It takes a session that
    /// read nothing of the file but the page before, with
    /// [`Self::prime`].
    pub fn page(mut self, file: &Path, records: PageRecords) -> Vec<Event> {
        let lines = match self.tool.framing(file) {
            Framing::Lines => split_lines(records.at, records.bytes),
            Framing::Document | Framing::Ignored => {
                let mut whole = FileRead::new(self.tool.framing(file));
                whole.take(records.at, records.bytes)
            }
        };
        let events = lines.into_iter().flat_map(|line| self.events(file, line));
        newest_first(events.collect())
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

    /// The events of `line`, a record of `file`: an unreadable one when it
    /// holds no JSON.
    pub(crate) fn events(&mut self, file: &Path, line: Line) -> Vec<Event> {
        let record = std::str::from_utf8(&line.bytes)
            .ok()
            .and_then(|text| Json::parse(text, line.at));
        let (timestamp, kinds) = match record {
            Some(record) => {
                let record = self.tool.record(file, &record);
                (record.timestamp, record.events)
            }
            None => {
                let text = String::from_utf8_lossy(line.bytes.trim_ascii()).into_owned();
                (None, vec![EventKind::Unreadable { line: text }])
            }
        };
        kinds
            .into_iter()
            .map(|kind| Event {
                file: file.to_owned(),
                offset: line.at,
                timestamp: timestamp.clone(),
                kind,
            })
            .collect()
    }
}

/// `events`, in file order, newest first, without the usages of a response
/// that a later usage of it replaces.
fn newest_first(events: Vec<Event>) -> Vec<Event> {
    let mut responses = HashSet::new();
    events
        .into_iter()
        .rev()
        .filter(|event| match &event.kind {
            EventKind::Usage(usage) => usage
                .response
                .as_ref()
                .is_none_or(|response| responses.insert(response.clone())),
            _ => true,
        })
        .collect()
}

#[cfg(test)]
mod tests;
