use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use crate::{
    Event, EventKind, Framing, Page, PageRecords, Tool,
    files::{FileRead, Line, split_lines},
    json::Json,
};

pub struct Session {
    tool: Box<dyn Tool>,
    files: HashMap<PathBuf, FileRead>,
}

impl Session {
    pub fn new(tool: impl Tool + 'static) -> Self {
        Self {
            tool: Box::new(tool),
            files: HashMap::new(),
        }
    }

    /// Bytes from offset 0 of a file it read before start that file over,
    /// as the follow sends a file its tool wrote anew.
    pub fn read(&mut self, file: &Path, offset: u64, bytes: &[u8]) -> Vec<Event> {
        let lines = self.file(file, offset).take(offset, bytes);
        lines
            .into_iter()
            .flat_map(|line| self.events(file, line))
            .collect()
    }

    pub fn makes_events(&self, file: &Path) -> bool {
        self.tool.framing(file) != Framing::Ignored
    }

    pub fn whole_to(&self, file: &Path) -> Option<u64> {
        self.files.get(file).map(FileRead::whole_to)
    }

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

    pub fn prime(&mut self, file: &Path, records: PageRecords) {
        self.read(file, records.at, records.bytes);
    }

    /// Of the usages of one response, it keeps the latest in file order, as
    /// a follow's reader keeps it.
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

    /// A follow marks the bytes of a file its tool wrote anew as a reset,
    /// which may start past offset 0 under a tail, so the app calls this
    /// before it reads them.
    pub fn start_over(&mut self, file: &Path) {
        self.tool.reset(file);
        self.files.remove(file);
    }

    fn file(&mut self, file: &Path, offset: u64) -> &mut FileRead {
        let framing = self.tool.framing(file);
        if offset == 0 && self.files.get(file).is_some_and(FileRead::started) {
            self.start_over(file);
        }
        self.files
            .entry(file.to_owned())
            .or_insert_with(|| FileRead::new(framing))
    }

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
