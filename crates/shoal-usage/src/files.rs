//! The reading of a session's files does blocking I/O and runs on the
//! blocking pool.
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs::File,
    io::{ErrorKind, Read as _, Seek as _, SeekFrom},
    path::{Path, PathBuf},
};

use agent_sessions::{Event, EventKind, Session};
use anyhow::{Context as _, Result};
use shoal_protocol::transcripts::{self, Found};

use crate::{
    drift::{Gained, Pending},
    plan::Step,
    positions::Recorded,
    reading::{Counted, Reading, Response},
    source::Source,
};

const MOST_AT_ONCE: u64 = 4 << 20;

pub(crate) struct SessionFiles {
    store: &'static dyn transcripts::Store,
    source: Source,
    found: Found,
    main: PathBuf,
    parser: Session,
    reading: Reading,
    /// The rollout of each subagent whose session is a file of its own
    /// that no event names, as Codex keeps one, by the subagent's ID.
    subagents: BTreeMap<String, PathBuf>,
    unplaced: Vec<Event>,
    read_to: HashMap<PathBuf, u64>,
    recorded: BTreeMap<PathBuf, Recorded>,
    /// What the files gained that no step judged yet.
    pending: Pending,
}

pub(crate) struct Advanced {
    pub reading: Option<SessionFiles>,
    pub source: Source,
    pub responses: Vec<Response>,
    pub ends: BTreeMap<PathBuf, Recorded>,
    /// What the files gained over the turn that ended, or until the agent
    /// ended; none while a turn goes on, whose usage its tool may not have
    /// written yet.
    pub gained: Option<Gained>,
}

impl SessionFiles {
    pub fn new(
        (store, found, main): (&'static dyn transcripts::Store, Found, PathBuf),
        source: Source,
        recorded: BTreeMap<PathBuf, Recorded>,
    ) -> Self {
        Self {
            store,
            source,
            found,
            parser: store.parser(),
            reading: Reading::new(main.clone()),
            pending: Pending::new(main.clone()),
            main,
            subagents: BTreeMap::new(),
            unplaced: Vec::new(),
            read_to: HashMap::new(),
            recorded,
        }
    }

    pub fn renew(&mut self, found: Found, source: Source) {
        self.found = found;
        self.source = source;
    }

    pub fn advance(mut self, step: Step, counted: &mut Counted) -> Result<Advanced> {
        let mut responses = self.read(counted)?;
        let source = self.source.clone();
        let gained = match step {
            Step::Read => None,
            Step::Settle { ended } => Some(self.pending.take_until(ended)),
            Step::Finish => Some(self.pending.take_all()),
        };
        let (reading, ends) = match step {
            Step::Read => {
                let ends = self.ends();
                self.recorded = ends.clone();
                (Some(self), ends)
            }
            Step::Settle { ended } => {
                responses.extend(self.reading.settle_until(ended, counted));
                let ends = self.ends();
                self.recorded = ends.clone();
                (Some(self), ends)
            }
            Step::Finish => {
                let ends = (self.ends().into_iter())
                    .map(|(file, recorded)| (file, recorded.finished()))
                    .collect();
                responses.extend(self.reading.finish(counted));
                (None, ends)
            }
        };
        Ok(Advanced {
            reading,
            source,
            responses,
            ends,
            gained,
        })
    }

    fn read(&mut self, counted: &mut Counted) -> Result<Vec<Response>> {
        self.start_over_if_rewritten()?;
        let mut responses = self.place_waiting(counted)?;
        let mut read = BTreeSet::new();
        loop {
            let pending: Vec<(PathBuf, PathBuf)> = (self.paths())
                .filter(|(_, file)| !read.contains(file) && self.parser.makes_events(file))
                .collect();
            if pending.is_empty() {
                return Ok(responses);
            }
            for (path, file) in pending {
                responses.extend(self.read_file(&path, &file, counted)?);
                read.insert(file);
            }
        }
    }

    /// A file shorter than what it read of it means its tool wrote it anew,
    /// so the turns and calls it kept no longer hold. What it recorded of
    /// that file goes too.
    fn start_over_if_rewritten(&mut self) -> Result<()> {
        let mut rewritten = Vec::new();
        for (path, file) in self.paths() {
            let Some(read) = self.read_to.get(&file).copied() else {
                continue;
            };
            match std::fs::metadata(&path) {
                Ok(metadata) if metadata.len() < read => rewritten.push(file),
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(error).with_context(|| format!("read {}", path.display()));
                }
            }
        }
        if rewritten.is_empty() {
            return Ok(());
        }
        for file in rewritten {
            self.recorded.remove(&file);
        }
        self.parser = self.store.parser();
        self.reading = Reading::new(self.main.clone());
        self.pending = Pending::new(self.main.clone());
        self.read_to.clear();
        self.unplaced.clear();
        Ok(())
    }

    fn paths(&self) -> impl Iterator<Item = (PathBuf, PathBuf)> + '_ {
        let subagents =
            (self.subagents.values()).map(|file| (self.found.directory.join(file), file.clone()));
        self.found.paths().chain(subagents)
    }

    fn ends(&self) -> BTreeMap<PathBuf, Recorded> {
        let end = |file: &PathBuf| Recorded {
            to: self.parser.whole_to(file).unwrap_or(0),
            unfinished: self.reading.unfinished(file),
            held: self.reading.held_without_ids(file),
        };
        (self.read_to.keys())
            .map(|file| (file.clone(), end(file)))
            .collect()
    }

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
        if from == 0 {
            self.forget_rewritten(file, size);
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
            let recorded = &self.recorded;
            (self.pending).read(events.iter().filter(|event| !read_before(recorded, event)));
            from += bytes.len() as u64;
            let events: Vec<Event> = (events.into_iter())
                .filter(|event| !self.counted_before(event))
                .collect();
            let events: Vec<Event> = (events.into_iter())
                .map(|event| self.placed(event))
                .collect::<Result<_>>()?;
            responses.extend(self.reading.read(&events, counted));
        }
        self.read_to.insert(file.to_owned(), from);
        Ok(responses)
    }

    /// A file shorter than that was written anew, so its reports are not
    /// those the reading recorded.
    fn forget_rewritten(&mut self, file: &Path, size: u64) {
        if self
            .recorded
            .get(file)
            .is_some_and(|recorded| size < recorded.to)
        {
            self.recorded.remove(file);
        }
    }

    fn counted_before(&self, event: &Event) -> bool {
        let EventKind::Usage(usage) = &event.kind else {
            return false;
        };
        let recorded = self.recorded.get(&event.file);
        usage.response.is_none()
            && recorded.is_some_and(|recorded| recorded.recorded_without_id(event.offset))
    }

    /// A start whose rollout it does not find yet
    /// waits for the next reading.
    fn placed(&mut self, mut event: Event) -> Result<Event> {
        if let EventKind::Subagent { id, transcript, .. } = &mut event.kind
            && transcript.is_none()
            && !id.is_empty()
        {
            *transcript = self.subagent_rollout(id)?;
            if transcript.is_none() {
                self.unplaced.push(event.clone());
            }
        }
        Ok(event)
    }

    fn place_waiting(&mut self, counted: &mut Counted) -> Result<Vec<Response>> {
        let mut placed = Vec::new();
        for event in std::mem::take(&mut self.unplaced) {
            let event = self.placed(event)?;
            if matches!(
                &event.kind,
                EventKind::Subagent {
                    transcript: Some(_),
                    ..
                }
            ) {
                placed.push(event);
            }
        }
        Ok(self.reading.read(&placed, counted))
    }

    fn subagent_rollout(&mut self, id: &str) -> Result<Option<PathBuf>> {
        if let Some(file) = self.subagents.get(id) {
            return Ok(Some(file.clone()));
        }
        let files = self.store.session_files(&self.found.directory, id)?;
        let Some(file) = files.transcript else {
            return Ok(None);
        };
        self.subagents.insert(id.to_owned(), file.clone());
        Ok(Some(file))
    }
}

/// Whether an earlier reading, which recorded the files as `recorded`
/// says, read `event`: it judged what the event tells of the session's
/// format, or dropped it, as a daemon that restarted does.
fn read_before(recorded: &BTreeMap<PathBuf, Recorded>, event: &Event) -> bool {
    (recorded.get(&event.file)).is_some_and(|recorded| event.offset < recorded.to)
}

#[cfg(test)]
mod tests;
