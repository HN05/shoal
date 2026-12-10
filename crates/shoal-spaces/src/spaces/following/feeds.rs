//! The followers' shared reading of a session: what its tool appends to its
//! files is read and parsed once, on the blocking pool, and its events go to
//! every follower of the session.
use std::{
    collections::HashMap,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
};

use agent_sessions::Page;
use anyhow::{Context as _, Result};
use shoal_ids::{agent_session_ids::AgentSessionId, space_ids::SpaceId};
use shoal_protocol::{
    integrations::IntegrationKind,
    transcripts::{
        self,
        events::{FileIdentity, SessionEvents},
    },
};
use tokio::{sync::broadcast, task::AbortHandle};

use super::{POLL, SessionSource, pages::identity, reading};

/// How many batches a follower may fall behind before it reads the files
/// itself to catch up.
const BACKLOG: usize = 64;

/// The most of a file it reads at once, so a large append comes in parts.
const MOST_AT_ONCE: u64 = 4 << 20;

/// The feeds of the sessions someone follows, each while anyone does.
#[derive(Default)]
pub struct Feeds {
    feeds: tokio::sync::Mutex<HashMap<FeedKey, Weak<Feed>>>,
}

/// A session as the space that reported it follows it: two spaces may
/// report one ID for sessions whose files differ, as Shoal keeps each
/// space's ACP sessions apart.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct FeedKey {
    space: SpaceId,
    integration: IntegrationKind,
    session: AgentSessionId,
}

/// The reading of one session, which goes on until the last follower drops
/// it.
pub struct Feed {
    shared: Arc<Shared>,
    task: AbortHandle,
}

/// What a feed sends its followers.
#[derive(Debug, Clone)]
pub enum Fed {
    Events(Arc<SessionEvents>),
    /// The session's files could not be looked for or read, which ends the
    /// feed.
    Failed(Arc<str>),
}

/// Where the records a feed read of a file end, which its next events
/// start from.
#[derive(Debug, Clone)]
pub struct FileEnd {
    pub file: PathBuf,
    pub path: PathBuf,
    pub identity: FileIdentity,
    pub whole_to: u64,
}

struct Shared {
    source: SessionSource,
    fed: broadcast::Sender<Fed>,
    reading: Mutex<Reading>,
}

struct Reading {
    parser: agent_sessions::Session,
    files: HashMap<PathBuf, FeedFile>,
    /// It looked for the session's files before, so a file it finds now is
    /// new and read from its start.
    looked: bool,
}

struct FeedFile {
    path: PathBuf,
    identity: FileIdentity,
    /// Where the bytes it read end.
    read_to: u64,
    /// Where it started reading the file.
    start: u64,
}

impl Feeds {
    /// The feed of `source`'s session, started when nobody follows it yet.
    pub(super) async fn feed(&self, source: &SessionSource) -> Result<Arc<Feed>> {
        let key = FeedKey {
            space: source.session.space.clone(),
            integration: source.session.integration,
            session: source.session.session.session.clone(),
        };
        let mut feeds = self.feeds.lock().await;
        feeds.retain(|_, feed| feed.strong_count() > 0);
        let running = feeds.get(&key).and_then(Weak::upgrade);
        if let Some(feed) = running.filter(|feed| !feed.task.is_finished()) {
            return Ok(feed);
        }
        let feed = Arc::new(Feed::start(source).await?);
        feeds.insert(key, Arc::downgrade(&feed));
        Ok(feed)
    }
}

impl Feed {
    /// Reads where the session's files now end before it returns, so its
    /// first followers start from there.
    async fn start(source: &SessionSource) -> Result<Self> {
        let parser = (source.session.parser()).context("Shoal does not parse this tool's files")?;
        let shared = Arc::new(Shared {
            source: source.clone(),
            fed: broadcast::channel(BACKLOG).0,
            reading: Mutex::new(Reading {
                parser,
                files: HashMap::new(),
                looked: false,
            }),
        });
        Shared::step(shared.clone()).await?;
        let task = tokio::spawn(Shared::run(shared.clone())).abort_handle();
        Ok(Self { shared, task })
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Fed> {
        self.shared.fed.subscribe()
    }

    /// Where the records it read of each file end, for a follower to catch
    /// up to before it takes the events that come next. Taken on the
    /// blocking pool, since the feed holds its reading while it reads the
    /// files.
    pub async fn ends(&self) -> Result<Vec<FileEnd>> {
        let shared = self.shared.clone();
        let ends = tokio::task::spawn_blocking(move || shared.ends());
        ends.await.context("read where the session's files end")
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Shared {
    /// Reads what the tool appends until the feed is dropped or a file
    /// cannot be read.
    async fn run(self: Arc<Self>) {
        loop {
            tokio::time::sleep(POLL).await;
            if let Err(error) = Self::step(self.clone()).await {
                let _ = self.fed.send(Fed::Failed(format!("{error:#}").into()));
                return;
            }
        }
    }

    /// One look at the session's files, on the blocking pool.
    async fn step(self: Arc<Self>) -> Result<()> {
        tokio::task::spawn_blocking(move || self.read_appended())
            .await
            .context("read the session's files")?
    }

    fn ends(&self) -> Vec<FileEnd> {
        let reading = lock(&self.reading);
        let ends = reading.files.iter().map(|(file, read)| FileEnd {
            file: file.clone(),
            path: read.path.clone(),
            identity: read.identity.clone(),
            whole_to: reading.parser.whole_to(file).unwrap_or(read.start),
        });
        ends.collect()
    }

    fn read_appended(&self) -> Result<()> {
        let source = &self.source;
        let session = source.session.session.session.as_str();
        let found = transcripts::find(source.store, &source.environments.each(), session)?;
        let mut reading = lock(&self.reading);
        for (path, file) in found.iter().flat_map(transcripts::Found::paths) {
            if reading.parser.makes_events(&file) {
                self.read_file(&mut reading, file, path)?;
            }
        }
        reading.looked = true;
        Ok(())
    }

    /// Reads what the tool appended to `file`, at `path`, and sends its
    /// events.
    fn read_file(&self, reading: &mut Reading, file: PathBuf, path: PathBuf) -> Result<()> {
        let mut opened = match std::fs::File::open(&path) {
            // A file its tool replaced may come back.
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            opened => opened.with_context(|| format!("read {}", file.display()))?,
        };
        let size = opened.metadata()?.len();
        let identity = identity(&mut opened)?;
        if let Some(reset) = reading.place(&file, path, &identity, size)? {
            self.send(reset);
        }
        if let Some(events) = reading.read_more(file, identity, size)? {
            self.send(events);
        }
        Ok(())
    }

    /// Sends `events` to the followers there are.
    fn send(&self, events: SessionEvents) {
        let _ = self.fed.send(Fed::Events(Arc::new(events)));
    }
}

impl Reading {
    /// Starts `file`, now `size` long, where it is read from: a file it
    /// reads for the first time near its end, unless it is new, and one its
    /// tool wrote anew there too. For a file written anew, the empty
    /// reset that tells the followers to catch up on it.
    fn place(
        &mut self,
        file: &Path,
        path: PathBuf,
        identity: &FileIdentity,
        size: u64,
    ) -> Result<Option<SessionEvents>> {
        let known = self.files.get(file);
        let rewritten =
            known.is_some_and(|known| known.identity != *identity || size < known.read_to);
        if known.is_some() && !rewritten {
            return Ok(None);
        }
        let start = match self.looked && !rewritten {
            true => 0,
            false => self.reading_start(file, &path, size)?,
        };
        self.parser.start_over(file);
        let read = FeedFile {
            path,
            identity: identity.clone(),
            read_to: start,
            start,
        };
        self.files.insert(file.to_owned(), read);
        let reset = SessionEvents {
            file: file.to_owned(),
            identity: identity.clone(),
            from: start,
            to: start,
            reset: true,
            events: Vec::new(),
        };
        Ok(rewritten.then_some(reset))
    }

    /// Where reading `file`, the file at `path` `size` long, starts: at the
    /// first record of the page before its last. Its followers catch up
    /// from there, so reading those records first leaves the parser with
    /// the state they hold, such as the last usage told. A record that
    /// spans those pages starts at its own start, which the end of the line
    /// before it tells.
    fn reading_start(&self, file: &Path, path: &Path, size: u64) -> Result<u64> {
        let last_page = Page::of(size);
        let page = last_page.before().unwrap_or(last_page);
        let at = page.read_from();
        let mut bytes = Vec::new();
        let mut opened = std::fs::File::open(path)?;
        reading::read_block(&mut opened, at, size - at, &mut bytes)?;
        let records = self.parser.page_records(file, page, (at, &bytes), true);
        match records {
            Some(records) if records.at < size => Ok(records.at),
            _ => Ok(reading::line_start(path, size)?),
        }
    }

    /// The events of the records `file`, now `size` long, gained since it
    /// was last read, at most [`MOST_AT_ONCE`] of its bytes; none when it
    /// completed no record.
    fn read_more(
        &mut self,
        file: PathBuf,
        identity: FileIdentity,
        size: u64,
    ) -> Result<Option<SessionEvents>> {
        let Some(read) = self.files.get_mut(&file) else {
            return Ok(None);
        };
        if size <= read.read_to {
            return Ok(None);
        }
        let mut bytes = Vec::new();
        let mut opened = std::fs::File::open(&read.path)?;
        let length = (size - read.read_to).min(MOST_AT_ONCE);
        reading::read_block(&mut opened, read.read_to, length, &mut bytes)?;
        let (offset, start) = (read.read_to, read.start);
        read.read_to += bytes.len() as u64;
        let from = self.parser.whole_to(&file).unwrap_or(start);
        let events = self.parser.read(&file, offset, &bytes);
        let to = self.parser.whole_to(&file).unwrap_or(from);
        Ok((to != from).then_some(SessionEvents {
            file,
            identity,
            from,
            to,
            reset: false,
            events,
        }))
    }
}

/// `mutex` locked: a reader that panicked left the reading as it was.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests;
