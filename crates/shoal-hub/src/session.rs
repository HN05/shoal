//! An open link after its handshake, on either side.
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use anyhow::{Result, anyhow, bail};
use shoal_daemon_base::slow_record::{SlowRecord, Unit};
use shoal_protocol::hub::link::{Call, Frame, Reply, SILENCE};
use shoal_protocol::profile::{self, Kind, Source};
use shoal_protocol::slow_units::UnitKind;
use tokio::{sync::oneshot, time::Instant};

use crate::{
    streams::{Incoming, Outgoing, Streams},
    transport::{Channel, Sender},
};

/// The error of a call answered with a `reply` of another kind.
pub(crate) fn unexpected(reply: Reply) -> anyhow::Error {
    anyhow!("the hub answered with an unexpected {reply:?}")
}

/// How long a call waits for its reply.
pub(crate) const CALL_TIMEOUT: Duration = Duration::from_secs(120);

/// The calls this side sends over a link, each waiting for its reply, and
/// the link's streams.
pub struct Calls {
    sender: Sender,
    streams: Streams,
    /// What the other side is, as failures name it: the hub, or a member.
    peer: String,
    /// The calls waiting for replies, none once the session ended, which
    /// fails them.
    pending: Mutex<Option<HashMap<u64, oneshot::Sender<Reply>>>>,
    next: AtomicU64,
}

impl Calls {
    pub fn new(sender: Sender, peer: impl Into<String>) -> Arc<Self> {
        Arc::new(Self {
            streams: Streams::new(sender.clone()),
            sender,
            peer: peer.into(),
            pending: Mutex::new(Some(HashMap::new())),
            next: AtomicU64::new(1),
        })
    }

    /// The other side's reply to `call`, failing as [`Reply::Failed`] does.
    pub async fn call(&self, call: Call) -> Result<Reply> {
        self.call_within(call, CALL_TIMEOUT).await
    }

    /// The other side's reply to `call` within `limit`, failing as
    /// [`Reply::Failed`] does.
    pub async fn call_within(&self, call: Call, limit: Duration) -> Result<Reply> {
        let _timed = LinkCall::start(call.name());
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (replied, reply) = oneshot::channel();
        match self.pending.lock().unwrap().as_mut() {
            Some(pending) => pending.insert(id, replied),
            None => return Err(Unsent(format!("the link to {} closed", self.peer)).into()),
        };
        // Forgets the call however its wait ends, also when its caller
        // drops it, as a caller's own timeout does.
        let _waiting = Waiting { calls: self, id };
        let sent_and_replied = async {
            let sent = crate::pieces::send(&self.sender, &Frame::Call { id, call }, false).await;
            sent.map_err(|error| Unsent(format!("{error:#}")))?;
            Ok::<_, Unsent>(reply.await)
        };
        let reply = match tokio::time::timeout(limit, sent_and_replied).await {
            Ok(Ok(reply)) => Ok(reply),
            Ok(Err(unsent)) => return Err(unsent.into()),
            Err(timeout) => Err(timeout),
        };
        let peer = &self.peer;
        match reply {
            Ok(Ok(Reply::Failed { message })) => bail!("{message}"),
            Ok(Ok(reply)) => Ok(reply),
            Ok(Err(_)) => {
                Err(Unanswered(format!("the link to {peer} closed before it answered")).into())
            }
            Err(_) => {
                let waited = limit.as_secs();
                Err(Unanswered(format!("{peer} did not answer within {waited}s")).into())
            }
        }
    }

    /// The stream the other side writes in answer to the call `call`
    /// makes of the new stream's number, once it replies that it does.
    pub async fn stream(&self, call: impl FnOnce(u64) -> Call) -> Result<Incoming> {
        let incoming = self.streams.open();
        match self.call(call(incoming.number())).await? {
            Reply::Streaming => Ok(incoming),
            reply => bail!(
                "{} answered a stream with an unexpected {reply:?}",
                self.peer
            ),
        }
    }

    /// The duplex stream the other side writes in answer to `call`, which names
    /// the new stream's number, once it replies that it does. Comes with this
    /// side's writer of the stream, which writes nothing before then.
    pub async fn duplex(&self, call: impl FnOnce(u64) -> Call) -> Result<(Incoming, Outgoing)> {
        let (incoming, outgoing) = self.streams.open_duplex();
        match self.call(call(incoming.number())).await? {
            Reply::Streaming => Ok((incoming, outgoing)),
            reply => bail!(
                "{} answered a stream with an unexpected {reply:?}",
                self.peer
            ),
        }
    }

    pub fn streams(&self) -> &Streams {
        &self.streams
    }

    fn replied(&self, id: u64, reply: Reply) {
        let waiting = self
            .pending
            .lock()
            .unwrap()
            .as_mut()
            .and_then(|pending| pending.remove(&id));
        if let Some(waiting) = waiting {
            let _ = waiting.send(reply);
        }
    }

    fn forget(&self, id: u64) {
        if let Some(pending) = self.pending.lock().unwrap().as_mut() {
            pending.remove(&id);
        }
    }

    /// Fail every call waiting for a reply, and refuse those made later,
    /// once the session ended.
    fn close(&self) {
        self.pending.lock().unwrap().take();
        self.streams.end();
    }
}

/// A call waiting for its reply, which [`Calls::forget`]s it once dropped.
struct Waiting<'a> {
    calls: &'a Calls,
    id: u64,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.calls.forget(self.id);
    }
}

/// A call that never left this side, which the other side never ran.
#[derive(Debug)]
pub struct Unsent(String);

/// A call the other side received but never answered, which it may have
/// run.
#[derive(Debug)]
pub struct Unanswered(pub(crate) String);

impl std::fmt::Display for Unsent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unsent {}

impl std::fmt::Display for Unanswered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unanswered {}

/// How a session ended.
pub enum End {
    /// The other side closed the link.
    Closed,
    /// It failed, or the other side went silent for [`SILENCE`].
    Lost(anyhow::Error),
    /// This side stopped it.
    Stopped,
}

/// Serve `channel` until it ends or `stop` resolves, answering the other
/// side's calls with `answer`, each a unit of work in `record`, and passing
/// replies to `calls`. An answer
/// comes with what it holds until its reply is written. The daemon
/// operation it holds keeps an update from exiting between a change and the
/// reply that reports it.
pub async fn serve<A, F, H>(
    channel: Channel,
    calls: &Calls,
    record: &Arc<SlowRecord>,
    answer: A,
    stop: impl Future<Output = ()>,
) -> End
where
    A: Fn(Call) -> F,
    F: Future<Output = (Reply, H)> + Send + 'static,
    H: Send + 'static,
{
    let end = exchange(channel, calls, record, answer, stop).await;
    calls.close();
    end
}

/// Exchange frames on `channel` until it ends or `stop` resolves.
async fn exchange<A, F, H>(
    mut channel: Channel,
    calls: &Calls,
    record: &Arc<SlowRecord>,
    answer: A,
    stop: impl Future<Output = ()>,
) -> End
where
    A: Fn(Call) -> F,
    F: Future<Output = (Reply, H)> + Send + 'static,
    H: Send + 'static,
{
    let sender = channel.sender();
    let mut pings = tokio::time::interval(SILENCE / 3);
    let mut heard = Instant::now();
    let mut assembly = crate::pieces::Assembly::default();
    tokio::pin!(stop);
    loop {
        tokio::select! {
            () = &mut stop => return End::Stopped,
            _ = pings.tick() => {
                if let Err(error) = sender.try_send(&Frame::Ping) {
                    return End::Lost(error);
                }
            }
            () = tokio::time::sleep_until(heard + SILENCE) => {
                return End::Lost(anyhow!("heard nothing for {}s", SILENCE.as_secs()));
            }
            frame = channel.receive::<Frame>() => {
                heard = Instant::now();
                let frame = match frame {
                    Ok(Some(Frame::Piece { id, data, more })) => {
                        match assembly.take(id, data, more) {
                            Ok(Some(frame)) => frame,
                            Ok(None) => continue,
                            Err(error) => return End::Lost(error),
                        }
                    }
                    Ok(Some(frame)) => frame,
                    Ok(None) => return End::Closed,
                    Err(error) => return End::Lost(error),
                };
                match calls.streams.take(&frame) {
                    Ok(true) => continue,
                    Ok(false) => {}
                    Err(error) => return End::Lost(error),
                }
                match frame {
                    Frame::Ping => {
                        if let Err(error) = sender.try_send(&Frame::Pong) {
                            return End::Lost(error);
                        }
                    }
                    Frame::Pong => {}
                    Frame::Reply { id, reply } => calls.replied(id, reply),
                    Frame::Call { id, call } => {
                        let (unit, span) = answer_unit(&call);
                        let (answer, sender) = (answer(call), sender.clone());
                        let record = record.clone();
                        // Detached: an answer that changes something finishes,
                        // and drops what it holds, even once the link ends.
                        tokio::spawn(async move {
                            let (reply, held) = record.timed(unit, &span, answer).await;
                            let reply = Frame::Reply { id, reply };
                            let _ = crate::pieces::send(&sender, &reply, true).await;
                            drop((held, span));
                        });
                    }
                    frame => {
                        let frame = crate::shown(&format!("{frame:?}"));
                        return End::Lost(anyhow!("unexpected hub link frame {frame}"));
                    }
                }
            }
        }
    }
}

/// The unit of work that answering `call` is, acting for the space the call
/// acts for, with its profile span.
fn answer_unit(call: &Call) -> (Unit, Option<profile::Span>) {
    let name = call.name();
    let span = profile::span("answer", || name.clone());
    let unit = Unit::new(UnitKind::Answer, name).acting_for(call.acts_for());
    (unit, span)
}

/// A call on the link, timed until its reply as a step of the unit of
/// work that makes it, and with a timing line when profiling.
struct LinkCall {
    name: String,
    started: Instant,
    _span: Option<profile::Span>,
}

impl LinkCall {
    fn start(name: String) -> Self {
        Self {
            _span: profile::span("link", || name.clone()),
            started: Instant::now(),
            name,
        }
    }
}

impl Drop for LinkCall {
    fn drop(&mut self) {
        let name = std::mem::take(&mut self.name);
        profile::step(Kind::HubCall, self.started.elapsed(), || Source::Text(name));
    }
}

/// The reply a call that failed with `result`'s error gets.
pub fn reply(result: Result<Reply>) -> Reply {
    result.unwrap_or_else(|error| Reply::Failed {
        message: format!("{error:#}"),
    })
}

#[cfg(test)]
mod tests;
