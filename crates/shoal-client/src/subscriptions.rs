//! Subscriptions to the records of some topics: a snapshot, then their
//! changes.
use shoal_protocol::subscriptions::Update;
use shoal_protocol::subscriptions::records::{Record, Topic};

use anyhow::Result;
use tokio::{io::BufReader, net::UnixStream};

use crate::connection::{self, Daemon};
use shoal_protocol::{
    log::LogTopic,
    protocol::{Body, Responses, SubscriptionMethod},
};

/// What a subscription reports next.
#[derive(Debug)]
pub enum Event {
    Update(Update),
    /// Its connection closed, as when the daemon restarts. The next call
    /// subscribes again, giving the daemon time to come back.
    Disconnected,
}

/// A subscription to the records of some topics.
pub struct Subscription<D> {
    daemon: D,
    topics: Vec<Topic>,
    log: Option<LogTopic>,
    stream: Option<Responses<BufReader<UnixStream>>>,
    /// The first snapshot, until [`Self::next`] returns it.
    first: Option<Vec<Record>>,
}

impl<D: Daemon> Subscription<D> {
    /// Subscribe to `topics` on `daemon`, failing at once when the daemon
    /// refuses.
    pub async fn open(daemon: D, topics: Vec<Topic>) -> Result<Self> {
        Self::open_with(daemon, topics, None).await
    }

    /// Subscribe to the entries of one space's log as `log` asks, each a
    /// [`Record::LogEntry`].
    pub async fn follow_log(daemon: D, log: LogTopic) -> Result<Self> {
        Self::open_with(daemon, Vec::new(), Some(log)).await
    }

    async fn open_with(daemon: D, topics: Vec<Topic>, log: Option<LogTopic>) -> Result<Self> {
        let (stream, records) = subscribe(&daemon, &topics, log.as_ref()).await?;
        Ok(Self {
            daemon,
            topics,
            log,
            stream: Some(stream),
            first: Some(records),
        })
    }

    /// The next update: first the snapshot, then each change, and a new
    /// snapshot once the subscription reconnected after a daemon restart.
    /// Cancelling it, as `tokio::select!` does, loses no update.
    pub async fn next(&mut self) -> Result<Update> {
        loop {
            if let Event::Update(update) = self.next_event().await? {
                return Ok(update);
            }
        }
    }

    /// The next update, as [`Self::next`] gives it, or that the connection
    /// closed, which a client reports while the subscription reconnects.
    pub async fn next_event(&mut self) -> Result<Event> {
        if let Some(records) = self.first.take() {
            return Ok(Event::Update(Update::Snapshot {
                records,
                resynced: false,
            }));
        }
        let Some(stream) = &mut self.stream else {
            let (stream, records) =
                resubscribe(&self.daemon, &self.topics, self.log.as_ref()).await?;
            self.stream = Some(stream);
            return Ok(Event::Update(Update::Snapshot {
                records,
                resynced: true,
            }));
        };
        match stream.next().await {
            Ok(response) => match response.body.into_result()? {
                Body::RecordChanged(record) => Ok(Event::Update(Update::Changed(Box::new(record)))),
                Body::RecordRemoved(key) => Ok(Event::Update(Update::Removed(key))),
                body => Err(body.unexpected("RecordChanged")),
            },
            Err(error) if connection::stream_closed(&error) => {
                self.stream = None;
                Ok(Event::Disconnected)
            }
            Err(error) => Err(error),
        }
    }
}

async fn subscribe(
    daemon: &impl Daemon,
    topics: &[Topic],
    log: Option<&LogTopic>,
) -> Result<(Responses<BufReader<UnixStream>>, Vec<Record>)> {
    let method = SubscriptionMethod::Subscribe {
        topics: topics.to_vec(),
        log: log.cloned(),
    };
    let (stream, body) = connection::open_buffered(daemon, method).await?;
    Ok((Responses::new(stream), Vec::try_from(body)?))
}

/// [`subscribe`] again, giving a restarting daemon time to come back and
/// know a scoped caller once its wrapper reattaches.
async fn resubscribe(
    daemon: &impl Daemon,
    topics: &[Topic],
    log: Option<&LogTopic>,
) -> Result<(Responses<BufReader<UnixStream>>, Vec<Record>)> {
    connection::after_restart(|| subscribe(daemon, topics, log)).await
}

#[cfg(test)]
mod tests;
