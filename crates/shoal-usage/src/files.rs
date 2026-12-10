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
    pub source: Source,
    /// The session's files as they were last listed.
    found: Found,
    parser: Session,
    reading: Reading,
    /// The rollout of each subagent whose session is a file of its own
    /// that no event names, as Codex keeps one, by the subagent's ID.
    subagents: BTreeMap<String, PathBuf>,
    /// Where the bytes it read of each file end.
    read_to: HashMap<PathBuf, u64>,
    /// Where an earlier reading recorded each file to, whose usages without
    /// an ID it counted already.
    recorded: BTreeMap<PathBuf, u64>,
}

/// A reading once it took a step.
pub(crate) struct Advanced {
    /// The reading, unless it finished.
    pub reading: Option<SessionFiles>,
    /// What the records of its responses hold beside them.
    pub source: Source,
    pub responses: Vec<Response>,
    /// Where it recorded each file to: where the whole records it read end,
    /// or where the first report that waits for its subagent's turn starts.
    pub ends: BTreeMap<PathBuf, u64>,
}

impl SessionFiles {
    /// The reading from their start of `found`, the files of the session
    /// whose records hold `source`, kept as `store` keeps them, whose main
    /// agent writes `main`. An earlier reading of them recorded them to
    /// where `recorded` says.
    pub fn new(
        (store, found, main): (&'static dyn transcripts::Store, Found, PathBuf),
        source: Source,
        recorded: BTreeMap<PathBuf, u64>,
    ) -> Self {
        Self {
            store,
            source,
            found,
            parser: store.parser(),
            reading: Reading::new(main),
            subagents: BTreeMap::new(),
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

    /// Lists the session's files again where its tool keeps them.
    pub fn relist(&mut self) -> Result<()> {
        let session = self.source.session.as_str();
        let files = self.store.session_files(&self.found.directory, session)?;
        if !files.files.is_empty() {
            self.found.files = files;
        }
        Ok(())
    }

    /// Reads what the tool appended to the session's files, then takes
    /// `step`: the responses that completes and `counted` did not count,
    /// which it then counts.
    pub fn advance(mut self, step: Step, counted: &mut Counted) -> Result<Advanced> {
        let mut responses = self.read(counted)?;
        let (ends, source) = (self.ends(), self.source.clone());
        let reading = match step {
            Step::Read => Some(self),
            Step::Settle { ended } => {
                responses.extend(self.reading.settle_until(ended, counted));
                Some(self)
            }
            Step::Finish => {
                responses.extend(self.reading.finish(counted));
                None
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
        let mut responses = Vec::new();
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

    /// Each file of the session, at its path and as its tool's session
    /// directory names it.
    fn paths(&self) -> impl Iterator<Item = (PathBuf, PathBuf)> + '_ {
        let subagents =
            (self.subagents.values()).map(|file| (self.found.directory.join(file), file.clone()));
        self.found.paths().chain(subagents)
    }

    /// Where it recorded each file it read to.
    fn ends(&self) -> BTreeMap<PathBuf, u64> {
        let end = |file: &PathBuf| {
            let whole = self.parser.whole_to(file).unwrap_or(0);
            let held = self.reading.held_from(file);
            held.map_or(whole, |held| held.min(whole))
        };
        (self.read_to.keys())
            .map(|file| (file.clone(), end(file)))
            .collect()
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
            let events: Vec<Event> = (events.into_iter())
                .map(|event| self.placed(event))
                .collect::<Result<_>>()?;
            responses.extend(self.reading.read(&events, counted));
        }
        self.read_to.insert(file.to_owned(), from);
        Ok(responses)
    }

    /// Whether `event` is a usage without an ID that an earlier reading
    /// recorded.
    fn counted_before(&self, event: &Event) -> bool {
        let EventKind::Usage(usage) = &event.kind else {
            return false;
        };
        let recorded = self.recorded.get(&event.file);
        usage.response.is_none() && recorded.is_some_and(|end| event.offset < *end)
    }

    /// `event`, naming the rollout of the subagent it starts where its
    /// tool keeps the subagent's session as a file of its own that the
    /// event does not name.
    fn placed(&mut self, mut event: Event) -> Result<Event> {
        if let EventKind::Subagent { id, file, .. } = &mut event.kind
            && file.is_none()
            && !id.is_empty()
        {
            *file = self.subagent_rollout(id)?;
        }
        Ok(event)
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
