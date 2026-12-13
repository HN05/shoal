use std::{sync::Arc, time::Duration};

use anyhow::{Result, anyhow, bail};
use shoal_daemon_base::slow_record::{SlowRecord, Unit};
use shoal_protocol::hub::link::{Call, Reply, SILENCE};
use shoal_protocol::profile::{self, Kind, Source};
use shoal_protocol::slow_units::UnitKind;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::mpsc,
    time::Instant,
};

pub use crate::multiplex::{End, Side};
use crate::{
    frames::Message,
    multiplex::{Accepted, Driver, LinkStream, Multiplexer, multiplex},
    streams::{Answering, Asked, Exchange, FrameWriter, Incoming, Outgoing, split},
};

pub(crate) fn unexpected(reply: Reply) -> anyhow::Error {
    anyhow!("the hub answered with an unexpected {reply:?}")
}

pub(crate) const CALL_TIMEOUT: Duration = Duration::from_secs(120);

pub struct Calls {
    multiplexer: Multiplexer,
    peer: String,
}

pub struct Served {
    accepted: Accepted,
    driver: Driver,
}

pub fn open(
    io: impl AsyncRead + AsyncWrite + Send + Unpin + 'static,
    side: Side,
    peer: impl Into<String>,
) -> (Arc<Calls>, Served) {
    let (multiplexer, accepted, driver) = multiplex(io, side);
    let calls = Arc::new(Calls {
        multiplexer,
        peer: peer.into(),
    });
    (calls, Served { accepted, driver })
}

impl Calls {
    pub async fn call(&self, call: Call) -> Result<Reply> {
        self.call_within(call, CALL_TIMEOUT).await
    }

    pub async fn call_within(&self, call: Call, limit: Duration) -> Result<Reply> {
        let (reply, _) = self.ask(call, limit).await?;
        Ok(reply)
    }

    pub async fn stream(&self, call: Call) -> Result<Incoming> {
        Ok(self.streaming(call).await?.incoming())
    }

    pub async fn duplex(&self, call: Call) -> Result<(Incoming, Outgoing)> {
        Ok(self.streaming(call).await?.duplex())
    }

    pub(crate) async fn exchange(&self, call: Call) -> Result<(Reply, Asked)> {
        self.ask(call, CALL_TIMEOUT).await
    }

    async fn streaming(&self, call: Call) -> Result<Asked> {
        match self.exchange(call).await? {
            (Reply::Streaming, asked) => Ok(asked),
            (reply, _) => bail!(
                "{} answered a stream with an unexpected {reply:?}",
                self.peer
            ),
        }
    }

    async fn ask(&self, call: Call, limit: Duration) -> Result<(Reply, Asked)> {
        let _timed = LinkCall::start(call.name());
        let message = Message::of(&call).map_err(|error| Unsent(format!("{error:#}")))?;
        let peer = &self.peer;
        let asked = async {
            let unsent = |error: anyhow::Error| Unsent(format!("the link to {peer}: {error:#}"));
            let stream = self.multiplexer.open().await.map_err(unsent)?;
            let (mut reader, mut writer, link) = split(stream);
            writer
                .message(&message)
                .await
                .map_err(|_| unsent(anyhow!("{}", link.dropped())))?;
            let reply = reader.message::<Reply>(|| link.dropped()).await;
            let reply = reply.map_err(|error| {
                Unanswered(format!(
                    "the link to {peer} closed before it answered: {error:#}"
                ))
            })?;
            let asked = Asked {
                reader,
                writer,
                link,
            };
            Ok::<_, anyhow::Error>((reply, asked))
        };
        match tokio::time::timeout(limit, asked).await {
            Ok(Ok((Reply::Failed { message }, _))) => bail!("{message}"),
            Ok(answered) => answered,
            Err(_) => {
                let waited = limit.as_secs();
                Err(Unanswered(format!("{peer} did not answer within {waited}s")).into())
            }
        }
    }
}

/// The other side never ran the call.
#[derive(Debug)]
pub struct Unsent(String);

/// The other side may have run the call.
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

/// An unanswered call may have run.
pub(crate) fn never_heard(error: &anyhow::Error) -> bool {
    let unlinked =
        crate::refusal::Reason::of(error) == Some(crate::refusal::Reason::MachineUnreachable);
    !error.is::<Unanswered>() && (error.is::<Unsent>() || unlinked)
}

/// A caller waits out an unreachable machine as it waits out a link that is
/// down.
pub(crate) fn unreachable_if_cut(error: anyhow::Error) -> anyhow::Error {
    if !error.is::<Unsent>() && !error.is::<Unanswered>() {
        return error;
    }
    let reason = crate::refusal::Reason::MachineUnreachable;
    crate::refusal::Refusal::new(reason, format!("{error:#}")).into()
}

struct Received {
    call: Call,
    answering: Answering,
    replying: Replying,
}

/// The daemon operation an answer holds keeps an update from exiting
/// between a change and the reply that reports it.
pub async fn serve<A, F, H>(
    served: Served,
    calls: &Calls,
    record: &Arc<SlowRecord>,
    answer: A,
    stop: impl Future<Output = ()>,
) -> End
where
    A: Fn(Call, Answering) -> F,
    F: Future<Output = (Reply, H)> + Send + 'static,
    H: Send + 'static,
{
    let Served {
        mut accepted,
        driver,
    } = served;
    let (received, mut calls_received) = mpsc::unbounded_channel();
    let accepting = async {
        while let Some(stream) = accepted.next().await {
            tokio::spawn(receive_call(stream, received.clone()));
        }
        std::future::pending().await
    };
    let answering = async {
        while let Some(call) = calls_received.recv().await {
            answer_call(call, record, &answer);
        }
        std::future::pending().await
    };
    tokio::select! {
        end = driver.run(stop) => end,
        never = accepting => never,
        never = answering => never,
        never = keep_pinging(calls) => never,
    }
}

async fn receive_call(stream: LinkStream, received: mpsc::UnboundedSender<Received>) {
    let (mut reader, writer, link) = split(stream);
    let Ok(call) = reader.message::<Call>(|| link.dropped()).await else {
        return;
    };
    let (answering, exchange) = Answering::new(reader, link);
    let replying = Replying { writer, exchange };
    let _ = received.send(Received {
        call,
        answering,
        replying,
    });
}

fn answer_call<A, F, H>(received: Received, record: &Arc<SlowRecord>, answer: &A)
where
    A: Fn(Call, Answering) -> F,
    F: Future<Output = (Reply, H)> + Send + 'static,
    H: Send + 'static,
{
    let Received {
        call,
        answering,
        replying,
    } = received;
    if let Call::Ping = call {
        tokio::spawn(replying.reply(Reply::Pong));
        return;
    }
    let (unit, span) = answer_unit(&call);
    let answered = answer(call, answering);
    let record = record.clone();
    // Detached: an answer that changes something finishes, and drops what
    // it holds, even once the link ends.
    tokio::spawn(async move {
        let (reply, held) = record.timed(unit, &span, answered).await;
        replying.reply(reply).await;
        drop((held, span));
    });
}

/// The other side hears from this one while nothing else crosses the link.
async fn keep_pinging(calls: &Calls) -> std::convert::Infallible {
    let mut pings = tokio::time::interval(SILENCE / 3);
    loop {
        pings.tick().await;
        let _ = calls.call_within(Call::Ping, SILENCE / 3).await;
    }
}

struct Replying {
    writer: FrameWriter,
    exchange: Arc<std::sync::Mutex<Exchange>>,
}

impl Replying {
    /// Bounded by [`SILENCE`], since an answer that changed something holds
    /// its daemon operation until then.
    async fn reply(self, reply: Reply) {
        let resetter = self.writer.io().resetter();
        if tokio::time::timeout(SILENCE, self.deliver(reply))
            .await
            .is_err()
        {
            resetter.reset();
        }
    }

    async fn deliver(mut self, reply: Reply) {
        let message = Message::of(&reply).or_else(|error| {
            Message::of(&Reply::Failed {
                message: format!("{error:#}"),
            })
        });
        let Ok(message) = message else {
            return;
        };
        let written = self.writer.message(&message).await;
        let (handed, reader) = Exchange::replied(&self.exchange);
        if let (Some(handed), Ok(())) = (handed, written) {
            if let Err(mut writer) = handed.send(self.writer) {
                writer.close().await;
            }
            return;
        }
        self.writer.close().await;
        if let Some(reader) = reader {
            reader.lock().await.ended().await;
        }
    }
}

fn answer_unit(call: &Call) -> (Unit, Option<profile::Span>) {
    let name = call.name();
    let span = profile::span("answer", || name.clone());
    let unit = Unit::new(UnitKind::Answer, name).acting_for(call.acts_for());
    (unit, span)
}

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

pub fn reply(result: Result<Reply>) -> Reply {
    result.unwrap_or_else(|error| Reply::Failed {
        message: format!("{error:#}"),
    })
}

#[cfg(test)]
mod tests;
