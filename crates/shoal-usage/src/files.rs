//! The reading of one session's files as its tool appends to them, which
//! does blocking I/O and runs on the blocking pool.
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
    plan::Step,
    positions::Recorded,
    reading::{Counted, Reading, Response},
    source::Source,
};

/// The most of a file it reads at once, so a large file comes in parts.
const MOST_AT_ONCE: u64 = 4 << 20;

/// What it read of one session's files, kept between readings.
pub(crate) struct SessionFiles {
    store: &'static dyn transcripts::Store,
    /// What each record of the session holds beside its response, as its
    /// last reading took it.
    source: Source,
    /// The session's files as they were last listed.
    found: Found,
    /// The file the session's main agent writes.
    main: PathBuf,
    parser: Session,
    reading: Reading,
    /// The rollout of each subagent whose session is a file of its own
    /// that no event names, as Codex keeps one, by the subagent's ID.
    subagents: BTreeMap<String, PathBuf>,
    /// The starts of subagents whose own rollout it did not find yet,
    /// which each reading looks for again.
    unplaced: Vec<Event>,
    /// Where the bytes it read of each file end.
    read_to: HashMap<PathBuf, u64>,
    /// What the readings recorded of each file, whose usages without an ID
    /// they counted already.
    recorded: BTreeMap<PathBuf, Recorded>,
}

/// A reading once it took a step.
pub(crate) struct Advanced {
    /// The reading, unless it finished.
    pub reading: Option<SessionFiles>,
    /// What the records of its responses hold beside them.
    pub source: Source,
    pub responses: Vec<Response>,
    /// What it recorded of each file it read.
    pub ends: BTreeMap<PathBuf, Recorded>,
}

impl SessionFiles {
    /// The reading from their start of `found`, the files of the session
    /// whose records hold `source`, kept as `store` keeps them, whose main
    /// agent writes `main`. An earlier reading of them recorded them to
    /// what `recorded` says.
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
            main,
            subagents: BTreeMap::new(),
            unplaced: Vec::new(),
            read_to: HashMap::new(),
            recorded,
        }
    }

    /// Takes `found`, the session's files as they are listed now, and
    /// `source`, what its records now hold.
    pub fn renew(&mut self, found: Found, source: Source) {
        self.found = found;
        self.source = source;
    }

    /// Reads what the tool appended to the session's files, then takes
    /// `step`: the responses that completes and `counted` did not count,
    /// which it then counts.
    pub fn advance(mut self, step: Step, counted: &mut Counted) -> Result<Advanced> {
        let mut responses = self.read(counted)?;
        let source = self.source.clone();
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
        })
    }

    /// The responses that what the tool appended to the session's files
    /// completes, its subagents' own rollouts included, as it finds them.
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

    /// Read every file from its start again, from the first prompt on,
    /// once a file it read is shorter than what it read of it: its tool
    /// wrote it anew, so the turns and calls it kept no longer hold. What
    /// it recorded of that file goes too.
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
        self.read_to.clear();
        self.unplaced.clear();
        Ok(())
    }

    /// Each file of the session, at its path and as its tool's session
    /// directory names it.
    fn paths(&self) -> impl Iterator<Item = (PathBuf, PathBuf)> + '_ {
        let subagents =
            (self.subagents.values()).map(|file| (self.found.directory.join(file), file.clone()));
        self.found.paths().chain(subagents)
    }

    /// What it recorded of each file it read.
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

    /// The responses that the bytes appended to `file`, at `path`, complete.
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

    /// Forget what an earlier reading recorded of `file`, now `size` long,
    /// once the file is shorter than that: its tool wrote it anew, so its
    /// reports are not those the reading recorded.
    fn forget_rewritten(&mut self, file: &Path, size: u64) {
        if self
            .recorded
            .get(file)
            .is_some_and(|recorded| size < recorded.to)
        {
            self.recorded.remove(file);
        }
    }

    /// Whether `event` is a usage without an ID that an earlier reading
    /// recorded.
    fn counted_before(&self, event: &Event) -> bool {
        let EventKind::Usage(usage) = &event.kind else {
            return false;
        };
        let recorded = self.recorded.get(&event.file);
        usage.response.is_none()
            && recorded.is_some_and(|recorded| recorded.recorded_without_id(event.offset))
    }

    /// `event`, naming the rollout of the subagent it starts where its
    /// tool keeps the subagent's session as a file of its own that the
    /// event does not name. A start whose rollout it does not find yet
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

    /// The responses that the starts of subagents whose rollout it now
    /// finds complete, once it names their rollouts.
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

    /// The file of the subagent `id`'s own session, once its tool wrote it.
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

#[cfg(test)]
mod tests;
