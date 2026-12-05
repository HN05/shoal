//! The streams of a link: yamux over the link's sealed records, as
//! `docs/design/hub.md` (The link) says. One task per link, the
//! [`Driver`], owns the connection. The rest of Shoal opens streams through
//! a [`Multiplexer`] and takes the other side's from [`Accepted`], which
//! name nothing of yamux, so another carrier can serve them too.
use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex, OnceLock},
    task::{Context, Poll},
    time::Duration,
};

use anyhow::{Result, anyhow};
use shoal_protocol::hub::link::SILENCE;
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot},
    time::Instant,
};
use tokio_util::{
    compat::{Compat, FuturesAsyncReadCompatExt as _, TokioAsyncReadCompatExt as _},
    sync::{CancellationToken, WaitForCancellationFutureOwned},
};

/// The most streams each side has open at once. A further open waits for
/// one of them to end.
const OPEN_STREAMS: usize = 1024;

/// The most streams yamux keeps on either side, which ends the connection
/// once an inbound stream passes it. The two sides' counts lag each other
/// while closes cross, so it is twice what both sides open together.
const MAX_STREAMS: usize = 4 * OPEN_STREAMS;

/// The bytes the connection receives that no stream read yet: the least
/// yamux allows for [`MAX_STREAMS`] streams.
const RECEIVE_WINDOW: usize = MAX_STREAMS * yamux::DEFAULT_CREDIT as usize;

/// How long closing a link waits for what its streams wrote to go.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

/// Which side of the link this is, which yamux numbers streams by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Hub,
    Member,
}

/// How a link ended.
pub enum End {
    /// The other side closed it.
    Closed,
    /// It failed, or the other side went silent for [`SILENCE`].
    Lost(anyhow::Error),
    /// This side stopped it.
    Stopped,
}

/// What every stream of a link shares: whether the link ended and why,
/// and when the other side was last heard from.
pub struct Link {
    ended: CancellationToken,
    reason: OnceLock<String>,
    heard: Mutex<Instant>,
}

impl Link {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            ended: CancellationToken::new(),
            reason: OnceLock::new(),
            heard: Mutex::new(Instant::now()),
        })
    }

    /// End the link for `reason`, unless it ended already.
    fn end(&self, reason: String) {
        let _ = self.reason.set(reason);
        self.ended.cancel();
    }

    /// Why the link ended, once it did.
    pub fn ended(&self) -> Option<&str> {
        self.reason.get().map(String::as_str)
    }

    /// Why a stream of the link ended before its end: as the link ended,
    /// or else as the other side dropped it.
    pub fn dropped(&self) -> String {
        match self.ended() {
            Some(reason) => reason.to_owned(),
            None => "the other side dropped the stream".into(),
        }
    }

    fn heard(&self) -> Instant {
        *self.heard.lock().unwrap()
    }

    fn hear(&self) {
        *self.heard.lock().unwrap() = Instant::now();
    }
}

/// A stream a carrier carries, as yamux or a test gives it.
trait Carried: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Carried for T {}

/// One stream of a link, both ways. Once the link ends, a read or write
/// that would wait fails with why it ended.
pub struct LinkStream {
    io: Box<dyn Carried>,
    link: Arc<Link>,
    /// The link's end, as a reader waits for it, and as a writer does: a
    /// task that reads and one that writes each hear of it.
    read_ended: Pin<Box<WaitForCancellationFutureOwned>>,
    write_ended: Pin<Box<WaitForCancellationFutureOwned>>,
    /// The slot of [`OPEN_STREAMS`] that a stream this side opened holds.
    _slot: Option<OwnedSemaphorePermit>,
}

impl LinkStream {
    fn new(io: Box<dyn Carried>, link: &Arc<Link>, slot: Option<OwnedSemaphorePermit>) -> Self {
        Self {
            io,
            read_ended: Box::pin(link.ended.clone().cancelled_owned()),
            write_ended: Box::pin(link.ended.clone().cancelled_owned()),
            link: link.clone(),
            _slot: slot,
        }
    }

    /// The link the stream is on.
    pub fn link(&self) -> &Arc<Link> {
        &self.link
    }

    /// Two ends of one stream, over memory, on a link of their own.
    #[cfg(any(test, feature = "test-support"))]
    pub fn pair() -> (Self, Self) {
        let (ours, theirs) = tokio::io::duplex(1 << 16);
        let link = Link::new();
        (
            Self::new(Box::new(ours), &link, None),
            Self::new(Box::new(theirs), &link, None),
        )
    }

    /// Its reading half and its writing half, which share it until both
    /// are dropped or [`StreamWriter::reset`] drops it.
    pub fn split(self) -> (StreamReader, StreamWriter) {
        let shared = Arc::new(Mutex::new(Some(self)));
        (StreamReader(shared.clone()), StreamWriter(shared))
    }
}

/// `polled`, or why the link ended once it did: when `polled` would wait,
/// which `ended` wakes it from, fails, or for a read, `ends` the stream,
/// since yamux ends every stream of a link that failed. What a read finds
/// buffered still comes first.
fn unless_ended<T>(
    ended: &mut Pin<Box<WaitForCancellationFutureOwned>>,
    link: &Link,
    cx: &mut Context<'_>,
    (polled, ends): (Poll<io::Result<T>>, bool),
) -> Poll<io::Result<T>> {
    let failed = match &polled {
        Poll::Pending => ended.as_mut().poll(cx).is_ready(),
        Poll::Ready(Err(_)) => link.ended().is_some(),
        Poll::Ready(Ok(_)) => ends && link.ended().is_some(),
    };
    if !failed {
        return polled;
    }
    let reason = link.ended().unwrap_or("the link closed");
    Poll::Ready(Err(io::Error::new(
        io::ErrorKind::BrokenPipe,
        reason.to_owned(),
    )))
}

impl AsyncRead for LinkStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let polled = Pin::new(&mut this.io).poll_read(cx, buf);
        let ends = buf.remaining() > 0 && buf.filled().len() == before;
        unless_ended(&mut this.read_ended, &this.link, cx, (polled, ends))
    }
}

impl AsyncWrite for LinkStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let polled = Pin::new(&mut this.io).poll_write(cx, buf);
        unless_ended(&mut this.write_ended, &this.link, cx, (polled, false))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let polled = Pin::new(&mut this.io).poll_flush(cx);
        unless_ended(&mut this.write_ended, &this.link, cx, (polled, false))
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let polled = Pin::new(&mut this.io).poll_shutdown(cx);
        unless_ended(&mut this.write_ended, &this.link, cx, (polled, false))
    }
}

/// A stream as its halves share it, none once a writer reset it.
type Halves = Arc<Mutex<Option<LinkStream>>>;

/// `poll` of the stream `halves` share, failing once it was reset.
fn poll_shared<T>(
    halves: &Halves,
    poll: impl FnOnce(Pin<&mut LinkStream>) -> Poll<io::Result<T>>,
) -> Poll<io::Result<T>> {
    match halves.lock().unwrap().as_mut() {
        Some(stream) => poll(Pin::new(stream)),
        None => Poll::Ready(Err(io::Error::new(
            io::ErrorKind::BrokenPipe,
            "the stream was reset",
        ))),
    }
}

/// The reading half of a [`LinkStream`].
pub struct StreamReader(Halves);

/// The writing half of a [`LinkStream`].
pub struct StreamWriter(Halves);

impl StreamWriter {
    /// Drop the stream, which yamux tells the other side with a reset,
    /// whether or not its reading half is still held.
    pub fn reset(&self) {
        drop(self.0.lock().unwrap().take());
    }

    /// What resets the stream later, wherever the writer then is, without
    /// keeping it open.
    pub fn resetter(&self) -> Resetter {
        Resetter(Arc::downgrade(&self.0))
    }
}

/// Resets a stream, as [`StreamWriter::reset`] does, while it is open.
pub struct Resetter(std::sync::Weak<Mutex<Option<LinkStream>>>);

impl Resetter {
    pub fn reset(&self) {
        if let Some(halves) = self.0.upgrade() {
            drop(halves.lock().unwrap().take());
        }
    }
}

impl AsyncRead for StreamReader {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        poll_shared(&self.0, |stream| stream.poll_read(cx, buf))
    }
}

impl AsyncWrite for StreamWriter {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        poll_shared(&self.0, |stream| stream.poll_write(cx, buf))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        poll_shared(&self.0, |stream| stream.poll_flush(cx))
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        poll_shared(&self.0, |stream| stream.poll_shutdown(cx))
    }
}

/// Opens streams on a link, as many tasks as hold a clone of it.
#[derive(Clone)]
pub struct Multiplexer {
    opens: mpsc::UnboundedSender<oneshot::Sender<Result<LinkStream>>>,
    slots: Arc<Semaphore>,
    link: Arc<Link>,
}

impl Multiplexer {
    /// A new stream, once this side has fewer than [`OPEN_STREAMS`] open;
    /// failing once the link ended, also while it waits for one.
    pub async fn open(&self) -> Result<LinkStream> {
        let slot = tokio::select! {
            slot = self.slots.clone().acquire_owned() => {
                slot.map_err(|_| anyhow!("the link closed"))?
            }
            () = self.link.ended.cancelled() => return Err(self.ended()),
        };
        let (reply, opened) = oneshot::channel();
        self.opens.send(reply).map_err(|_| self.ended())?;
        let mut stream = opened.await.map_err(|_| self.ended())??;
        stream._slot = Some(slot);
        Ok(stream)
    }

    /// Why the link ended.
    fn ended(&self) -> anyhow::Error {
        anyhow!("{}", self.link.ended().unwrap_or("the link closed"))
    }
}

/// The streams the other side opened, in the order they came.
pub struct Accepted(mpsc::UnboundedReceiver<LinkStream>);

impl Accepted {
    /// The next stream the other side opened, none once the link ended.
    pub async fn next(&mut self) -> Option<LinkStream> {
        let mut stream = self.0.recv().await?;
        // An empty write acknowledges the stream, which the opener's yamux
        // otherwise counts as waiting until this side first writes: past
        // 256 such streams, it opens no more.
        let _ = tokio::io::AsyncWriteExt::write(&mut stream, &[]).await;
        Some(stream)
    }
}

/// The task that runs a link's yamux connection. It waits on nothing but
/// the connection, since every stream stalls while it does: the streams it
/// accepts wait in a queue without a bound, which [`MAX_STREAMS`] bounds.
pub struct Driver {
    connection: yamux::Connection<Compat<Watched>>,
    opens: mpsc::UnboundedReceiver<oneshot::Sender<Result<LinkStream>>>,
    /// An open that waits for yamux to take a new stream.
    opening: Option<oneshot::Sender<Result<LinkStream>>>,
    accepted: mpsc::UnboundedSender<LinkStream>,
    link: Arc<Link>,
}

/// The streams of a link over `io`, the bytes it carries, from `side`.
pub fn multiplex(
    io: impl AsyncRead + AsyncWrite + Send + Unpin + 'static,
    side: Side,
) -> (Multiplexer, Accepted, Driver) {
    let link = Link::new();
    let mode = match side {
        Side::Hub => yamux::Mode::Server,
        Side::Member => yamux::Mode::Client,
    };
    let watched = Watched {
        io: Box::new(io),
        link: link.clone(),
    };
    let connection = yamux::Connection::new(watched.compat(), config(), mode);
    let (opens, opens_received) = mpsc::unbounded_channel();
    let (accepted, accepting) = mpsc::unbounded_channel();
    let multiplexer = Multiplexer {
        opens,
        slots: Arc::new(Semaphore::new(OPEN_STREAMS)),
        link: link.clone(),
    };
    let driver = Driver {
        connection,
        opens: opens_received,
        opening: None,
        accepted,
        link,
    };
    (multiplexer, Accepted(accepting), driver)
}

fn config() -> yamux::Config {
    let mut config = yamux::Config::default();
    config.set_max_connection_receive_window(Some(RECEIVE_WINDOW));
    config.set_max_num_streams(MAX_STREAMS);
    config
}

impl Driver {
    /// Run the connection until it ends, the other side goes silent for
    /// [`SILENCE`], or `stop` resolves, which closes it once what the
    /// streams wrote went. Every stream ends with the link, with why it
    /// ended.
    pub async fn run(mut self, stop: impl Future<Output = ()>) -> End {
        let link = self.link.clone();
        tokio::pin!(stop);
        let end = loop {
            tokio::select! {
                () = &mut stop => break End::Stopped,
                () = tokio::time::sleep_until(link.heard() + SILENCE) => {
                    if link.heard() + SILENCE <= Instant::now() {
                        let silent = anyhow!("heard nothing for {}s", SILENCE.as_secs());
                        break End::Lost(silent);
                    }
                }
                end = std::future::poll_fn(|cx| self.poll(cx)) => break end,
            }
        };
        if let End::Stopped = end {
            let closing = std::future::poll_fn(|cx| self.connection.poll_close(cx));
            let _ = tokio::time::timeout(CLOSE_TIMEOUT, closing).await;
        }
        link.end(match &end {
            End::Closed => "the other side closed the link".into(),
            End::Lost(error) => format!("{error:#}"),
            End::Stopped => "the link closed".into(),
        });
        end
    }

    /// Open the streams asked for, then pass on those the other side
    /// opened, until the connection ends.
    fn poll(&mut self, cx: &mut Context<'_>) -> Poll<End> {
        if let Poll::Ready(end) = self.poll_opens(cx) {
            return Poll::Ready(end);
        }
        loop {
            match self.connection.poll_next_inbound(cx) {
                Poll::Ready(Some(Ok(stream))) => {
                    let stream = LinkStream::new(Box::new(stream.compat()), &self.link, None);
                    let _ = self.accepted.send(stream);
                }
                Poll::Ready(Some(Err(error))) => return Poll::Ready(self.lost(error)),
                Poll::Ready(None) => return Poll::Ready(End::Closed),
                Poll::Pending => return Poll::Pending,
            }
        }
    }

    /// Open a stream for each open asked for, as long as yamux takes them.
    fn poll_opens(&mut self, cx: &mut Context<'_>) -> Poll<End> {
        loop {
            let reply = match self.opening.take() {
                Some(reply) => reply,
                None => match self.opens.poll_recv(cx) {
                    Poll::Ready(Some(reply)) => reply,
                    Poll::Ready(None) | Poll::Pending => return Poll::Pending,
                },
            };
            if reply.is_closed() {
                continue;
            }
            match self.connection.poll_new_outbound(cx) {
                Poll::Ready(Ok(stream)) => {
                    let stream = LinkStream::new(Box::new(stream.compat()), &self.link, None);
                    let _ = reply.send(Ok(stream));
                }
                Poll::Ready(Err(error)) => return Poll::Ready(self.lost(error)),
                Poll::Pending => {
                    self.opening = Some(reply);
                    return Poll::Pending;
                }
            }
        }
    }

    /// How the connection ended with `error`: as the carrier failed, which
    /// [`Watched`] kept, else as yamux says.
    fn lost(&self, error: yamux::ConnectionError) -> End {
        match (self.link.ended(), error) {
            (Some(reason), _) => End::Lost(anyhow!("{reason}")),
            (None, yamux::ConnectionError::Closed) => End::Closed,
            (None, error) => End::Lost(error.into()),
        }
    }
}

/// The bytes a link carries, which end the link as soon as they fail,
/// before yamux hears of it, so that its streams fail with that error. What
/// comes counts as hearing from the other side.
struct Watched {
    io: Box<dyn Carried>,
    link: Arc<Link>,
}

impl Watched {
    fn watch<T>(&self, polled: Poll<io::Result<T>>) -> Poll<io::Result<T>> {
        if let Poll::Ready(Err(error)) = &polled {
            self.link.end(error.to_string());
        }
        polled
    }
}

impl AsyncRead for Watched {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let polled = Pin::new(&mut this.io).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = polled
            && buf.filled().len() > before
        {
            this.link.hear();
        }
        this.watch(polled)
    }
}

impl AsyncWrite for Watched {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let polled = Pin::new(&mut this.io).poll_write(cx, buf);
        this.watch(polled)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let polled = Pin::new(&mut this.io).poll_flush(cx);
        this.watch(polled)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let polled = Pin::new(&mut this.io).poll_shutdown(cx);
        this.watch(polled)
    }
}

#[cfg(test)]
mod tests;
