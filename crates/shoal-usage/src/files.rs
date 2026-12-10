//! The reading of one session's files as its tool appends to them, which
//! does blocking I/O and runs on the blocking pool.
use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::{ErrorKind, Read as _, Seek as _, SeekFrom},
    path::{Path, PathBuf},
};

use agent_sessions::{Event, EventKind, Session};
use anyhow::{Context as _, Result};
use shoal_protocol::transcripts::Found;

use crate::{
    plan::Step,
    reading::{Counted, Reading, Response},
};

/// The most of a file it reads at once, so a large file comes in parts.
const MOST_AT_ONCE: u64 = 4 << 20;

/// What it read of one session's files, kept between readings.
pub(crate) struct SessionFiles {
    parser: Session,
    reading: Reading,
    /// Where the bytes it read of each file end.
    read_to: HashMap<PathBuf, u64>,
    /// Where an earlier reading's whole records ended, whose usages
    /// without an ID it counted already.
    recorded: BTreeMap<PathBuf, u64>,
}

/// A reading once it took a step.
pub(crate) struct Advanced {
    /// The reading, unless it finished.
    pub reading: Option<SessionFiles>,
    pub responses: Vec<Response>,
    /// Where the whole records it read of each file end.
    pub ends: BTreeMap<PathBuf, u64>,
}

impl SessionFiles {
    /// The reading from their start of the files of a session whose main
    /// agent writes `main`, which `parser` parses. An earlier reading of
    /// them ended where `recorded` says.
    pub fn new(parser: Session, main: PathBuf, recorded: BTreeMap<PathBuf, u64>) -> Self {
        Self {
            parser,
            reading: Reading::new(main),
            read_to: HashMap::new(),
            recorded,
        }
    }

    /// Reads what the tool appended to `found`, the session's files, then
    /// takes `step`: the responses that completes and `counted` did not
    /// count, which it then counts.
    pub fn advance(mut self, found: &Found, step: Step, counted: &mut Counted) -> Result<Advanced> {
        let mut responses = self.read(found, counted)?;
        let ends = self.ends();
        let reading = match step {
            Step::Read => Some(self),
            Step::Settle => {
                responses.extend(self.reading.settle(counted));
                Some(self)
            }
            Step::Finish => {
                responses.extend(self.reading.finish(counted));
                None
            }
        };
        Ok(Advanced {
            reading,
            responses,
            ends,
        })
    }

    /// The responses that what the tool appended to `found` completes.
    fn read(&mut self, found: &Found, counted: &mut Counted) -> Result<Vec<Response>> {
        let mut responses = Vec::new();
        for (path, file) in found.paths() {
            if self.parser.makes_events(&file) {
                responses.extend(self.read_file(&path, &file, counted)?);
            }
        }
        Ok(responses)
    }

    /// Where the whole records it read of each file end.
    fn ends(&self) -> BTreeMap<PathBuf, u64> {
        let ends = (self.read_to.keys())
            .map(|file| (file.clone(), self.parser.whole_to(file).unwrap_or(0)));
        ends.collect()
    }

    /// The responses that the bytes appended to `file`, at `path`, complete.
    /// A file shorter than what it read, which its tool wrote anew, is read
    /// from its start.
    fn read_file(
        &mut self,
        path: &Path,
        file: &Path,
        counted: &mut Counted,
    ) -> Result<Vec<Response>> {
        let mut opened = match File::open(path) {
            // A file its tool replaced may come back.
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            opened => opened.with_context(|| format!("read {}", path.display()))?,
        };
        let size = opened.metadata()?.len();
        let mut from = self.read_to.get(file).copied().unwrap_or(0);
        if size < from {
            from = 0;
        }
        let mut responses = Vec::new();
        while from < size {
            let mut bytes = Vec::new();
            opened.seek(SeekFrom::Start(from))?;
            (&mut opened)
                .take((size - from).min(MOST_AT_ONCE))
                .read_to_end(&mut bytes)?;
            if bytes.is_empty() {
                break;
            }
            let events = self.parser.read(file, from, &bytes);
            from += bytes.len() as u64;
            let events: Vec<Event> = (events.into_iter())
                .filter(|event| !self.counted_before(event))
                .collect();
            responses.extend(self.reading.read(&events, counted));
        }
        self.read_to.insert(file.to_owned(), from);
        Ok(responses)
    }

    /// Whether `event` is a usage without an ID that an earlier reading
    /// counted: one its whole records held.
    fn counted_before(&self, event: &Event) -> bool {
        let EventKind::Usage(usage) = &event.kind else {
            return false;
        };
        let recorded = self.recorded.get(&event.file);
        usage.response.is_none() && recorded.is_some_and(|end| event.offset < *end)
    }
}

#[cfg(test)]
mod tests;
