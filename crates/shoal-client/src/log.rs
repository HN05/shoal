use std::collections::VecDeque;

use anyhow::Result;
use shoal_protocol::events::EventCursor;
use shoal_protocol::log::{LogEntry, LogFilter, LogTopic};
use shoal_protocol::subscriptions::{Update, records::Record};

use crate::connection::{self, Daemon};
use crate::subscriptions::{Event, Subscription};
use shoal_protocol::{protocol::SpaceMethod, space_names::SpaceSelector};

/// The newest `limit` events of `space`'s log, or Shoal's without one, that
/// `filter` shows, oldest first. A removed space is named by its last name
/// until its events expire.
pub async fn log(
    daemon: &impl Daemon,
    space: Option<SpaceSelector>,
    filter: LogFilter,
    limit: u32,
) -> Result<Vec<LogEntry>> {
    let method = SpaceMethod::SpaceLog {
        space,
        filter,
        limit,
    };
    connection::pages(daemon, method).await
}

/// The entries of a log as they arrive, oldest first, each once, also
/// across daemon restarts.
pub struct LogStream<D> {
    subscription: Subscription<D>,
    unseen: Unseen,
    ready: VecDeque<LogEntry>,
}

impl<D: Daemon> LogStream<D> {
    /// Follow the log `topic` names, starting with its newest `topic.limit`
    /// entries.
    pub async fn open(daemon: D, topic: LogTopic) -> Result<Self> {
        Ok(Self {
            subscription: Subscription::follow_log(daemon, topic).await?,
            unseen: Unseen::default(),
            ready: VecDeque::new(),
        })
    }

    /// The next entry this stream has not given. Cancelling it, as
    /// `tokio::select!` does, loses no entry.
    pub async fn next(&mut self) -> Result<LogEntry> {
        loop {
            if let LogEvent::Entry(entry) = self.next_event().await? {
                return Ok(entry);
            }
        }
    }

    /// The next entry, as [`Self::next`] gives it, or that the connection
    /// closed, which a client reports while the stream reconnects.
    pub async fn next_event(&mut self) -> Result<LogEvent> {
        loop {
            if let Some(entry) = self.ready.pop_front() {
                return Ok(LogEvent::Entry(entry));
            }
            match self.subscription.next_event().await? {
                Event::Update(update) => self.ready.extend(self.unseen.entries(update)),
                Event::Disconnected => return Ok(LogEvent::Disconnected),
            }
        }
    }
}

#[derive(Debug)]
pub enum LogEvent {
    Entry(LogEntry),
    /// Its connection closed, as when the daemon restarts. The next call
    /// subscribes again.
    Disconnected,
}

/// The entries of a log subscription's updates that a stream has not yet
/// given. A resync's snapshot repeats the entries given before it.
#[derive(Debug, Default)]
struct Unseen {
    last: Option<EventCursor>,
}

impl Unseen {
    fn entries(&mut self, update: Update) -> Vec<LogEntry> {
        let records = match update {
            Update::Snapshot { records, .. } => records,
            Update::Changed(record) => vec![*record],
            Update::Removed(_) => Vec::new(),
        };
        let mut entries = Vec::new();
        for record in records {
            let Record::LogEntry(entry) = record else {
                continue;
            };
            if self.last.is_some_and(|last| entry.id() <= last) {
                continue;
            }
            self.last = Some(entry.id());
            entries.push(*entry);
        }
        entries
    }
}

#[cfg(test)]
mod tests;
