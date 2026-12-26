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

use crate::time::UnixTime;

const OPEN_STREAMS: usize = 1024;

/// Yamux ends the connection once an inbound stream passes this. The two
/// sides' counts lag each other
/// while closes cross, so it is twice what both sides open together.
const MAX_STREAMS: usize = 4 * OPEN_STREAMS;

/// The least yamux allows for [`MAX_STREAMS`] streams.
const RECEIVE_WINDOW: usize = MAX_STREAMS * yamux::DEFAULT_CREDIT as usize;

const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Hub,
    Member,
}

pub enum End {
    Closed,
    Lost(anyhow::Error),
    Stopped,
}

pub struct Link {
    ended: CancellationToken,
    reason: OnceLock<String>,
    heard: Mutex<Heard>,
}

/// When a side last heard the other. The monotonic clock stops while the
/// machine sleeps, so the silence it measures leaves the sleep out, and the
/// time of day says when that was.
#[derive(Clone, Copy)]
struct Heard {
    instant: Instant,
    at: UnixTime,
}

impl Heard {
    fn now() -> Self {
        Self {
            instant: Instant::now(),
            at: UnixTime::now(),
        }
    }
}

impl Link {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            ended: CancellationToken::new(),
            reason: OnceLock::new(),
            heard: Mutex::new(Heard::now()),
        })
    }

    fn end(&self, reason: String) {
        let _ = self.reason.set(reason);
        self.ended.cancel();
    }

    pub fn ended(&self) -> Option<&str> {
        self.reason.get().map(String::as_str)
    }

    pub fn dropped(&self) -> String {
        match self.ended() {
            Some(reason) => reason.to_owned(),
            None => "the other side dropped the stream".into(),
        }
    }

    fn heard(&self) -> Instant {
        self.heard.lock().unwrap().instant
    }

    pub(crate) fn heard_at(&self) -> UnixTime {
        self.heard.lock().unwrap().at
    }

    fn hear(&self) {
        *self.heard.lock().unwrap() = Heard::now();
    }
}

trait Carried: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Carried for T {}

pub struct LinkStream {
    io: Box<dyn Carried>,
    link: Arc<Link>,
    read_ended: Pin<Box<WaitForCancellationFutureOwned>>,
    write_ended: Pin<Box<WaitForCancellationFutureOwned>>,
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

    pub fn link(&self) -> &Arc<Link> {
        &self.link
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn pair() -> (Self, Self) {
        let (ours, theirs) = tokio::io::duplex(1 << 16);
        let link = Link::new();
        (
            Self::new(Box::new(ours), &link, None),
            Self::new(Box::new(theirs), &link, None),
        )
    }

    pub fn split(self) -> (StreamReader, StreamWriter) {
        let shared = Arc::new(Mutex::new(Some(self)));
        (StreamReader(shared.clone()), StreamWriter(shared))
    }
}

/// Yamux ends every stream of a link that failed, so a read `ends` the
/// stream.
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

type Halves = Arc<Mutex<Option<LinkStream>>>;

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

pub struct StreamReader(Halves);

pub struct StreamWriter(Halves);

impl StreamWriter {
    /// Yamux tells the other side with a reset, whether or not the reading
    /// half is still held.
    pub fn reset(&self) {
        drop(self.0.lock().unwrap().take());
    }

    pub fn resetter(&self) -> Resetter {
        Resetter(Arc::downgrade(&self.0))
    }
}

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

#[derive(Clone)]
pub struct Multiplexer {
    opens: mpsc::UnboundedSender<oneshot::Sender<Result<LinkStream>>>,
    slots: Arc<Semaphore>,
    link: Arc<Link>,
}

impl Multiplexer {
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

    fn ended(&self) -> anyhow::Error {
        anyhow!("{}", self.link.ended().unwrap_or("the link closed"))
    }
}

pub struct Accepted(mpsc::UnboundedReceiver<LinkStream>);

impl Accepted {
    pub async fn next(&mut self) -> Option<LinkStream> {
        let mut stream = self.0.recv().await?;
        // An empty write acknowledges the stream, which the opener's yamux
        // otherwise counts as waiting until this side first writes: past
        // 256 such streams, it opens no more.
        let _ = tokio::io::AsyncWriteExt::write(&mut stream, &[]).await;
        Some(stream)
    }
}

/// The driver waits on nothing but the connection, since every stream
/// stalls while it does. So the streams it accepts wait in a queue without
/// a bound, which [`MAX_STREAMS`] bounds.
pub struct Driver {
    connection: yamux::Connection<Compat<Watched>>,
    opens: mpsc::UnboundedReceiver<oneshot::Sender<Result<LinkStream>>>,
    opening: Option<oneshot::Sender<Result<LinkStream>>>,
    accepted: mpsc::UnboundedSender<LinkStream>,
    link: Arc<Link>,
}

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

    fn lost(&self, error: yamux::ConnectionError) -> End {
        match (self.link.ended(), error) {
            (Some(reason), _) => End::Lost(anyhow!("{reason}")),
            (None, yamux::ConnectionError::Closed) => End::Closed,
            (None, error) => End::Lost(error.into()),
        }
    }
}

/// Ends the link as soon as the carrier fails, before yamux hears of it, so
/// that its streams fail with that error.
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
