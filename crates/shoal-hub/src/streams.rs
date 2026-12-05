//! Byte streams over a link: the answer to a streaming call, which follows
//! its reply on the call's own stream of the link, and for a duplex call
//! what its caller writes after the call. Each chunk compresses alone, as
//! `docs/design/hub.md` says, and a relay passes it on as it came.
use std::{
    io::{Read as _, Write as _},
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

use anyhow::{Context as _, Result, anyhow, bail};
use shoal_core::fsutil::off_runtime;
use shoal_protocol::hub::link::SILENCE;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::{
    frames::{self, CHUNK, Chunk, Frame},
    multiplex::{Link, LinkStream, StreamReader, StreamWriter},
};

pub(crate) type FrameReader = frames::Reader<StreamReader>;
pub(crate) type FrameWriter = frames::Writer<StreamWriter>;

/// The reading half of a stream, which an [`Incoming`] reads and the
/// answer's [`Outgoing`] watches for the caller's going.
type Shared = Arc<tokio::sync::Mutex<FrameReader>>;

/// The two halves of `stream`, with its link.
pub(crate) fn split(stream: LinkStream) -> (FrameReader, FrameWriter, Arc<Link>) {
    let link = stream.link().clone();
    let (read, write) = stream.split();
    (frames::Reader::new(read), frames::Writer::new(write), link)
}

/// A stream this side reads.
pub struct Incoming {
    frames: Shared,
    link: Arc<Link>,
    writing: Writing,
    ended: bool,
}

/// What this side writes on a stream it reads.
enum Writing {
    /// Nothing: the caller of a call that only reads its answer keeps the
    /// writing half, which keeps the stream open while it reads.
    Kept { _writer: FrameWriter },
    /// What its own writer of a duplex stream writes.
    Sibling(Tie),
}

/// What ties this side's reader and writer of a duplex stream together.
#[derive(Clone, Default)]
struct Tie {
    /// Cancelled once the writer is gone, so that the reader, dropped,
    /// reads no longer.
    writer_gone: CancellationToken,
    /// Cancelled once the reader read the end or was dropped, so that the
    /// writer may watch for the other side's going without taking what
    /// the reader still reads.
    reader_done: CancellationToken,
}

impl Drop for Incoming {
    /// Read what still comes of a duplex stream dropped before its end, in
    /// the background and while this side's own writer keeps the stream
    /// open, so that the other side's writer never waits on a full window.
    fn drop(&mut self) {
        let Writing::Sibling(tie) = &self.writing else {
            return;
        };
        tie.reader_done.cancel();
        if self.ended || tie.writer_gone.is_cancelled() {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let (frames, writer_gone) = (self.frames.clone(), tie.writer_gone.clone());
        runtime.spawn(async move {
            tokio::select! {
                () = async { frames.lock_owned().await.ended().await } => {}
                () = writer_gone.cancelled() => {}
            }
        });
    }
}

impl Incoming {
    fn new(frames: Shared, link: Arc<Link>, writing: Writing) -> Self {
        Self {
            frames,
            link,
            writing,
            ended: false,
        }
    }

    /// The stream's next bytes, none once it ended; an error once its
    /// writer ended it with one, dropped it, or the link ended. Cancelling
    /// it, as `tokio::select!` does, loses nothing.
    pub async fn next(&mut self) -> Result<Option<Vec<u8>>> {
        self.next_chunk().await?.map(Chunk::open).transpose()
    }

    /// [`Self::next`], as the bytes came over the link.
    async fn next_chunk(&mut self) -> Result<Option<Chunk>> {
        if self.ended {
            return Ok(None);
        }
        let link = &self.link;
        let frame = self.frames.lock().await.next(|| link.dropped()).await;
        let ended = match frame {
            Ok(Frame::Chunk(chunk)) => return Ok(Some(chunk)),
            Ok(Frame::End(None)) => Ok(None),
            Ok(Frame::End(Some(error))) => Err(anyhow!("{error}")),
            Ok(Frame::Message(_)) => Err(anyhow!("a hub link message inside a stream's bytes")),
            Err(error) => Err(error),
        };
        self.ended = true;
        if let Writing::Sibling(tie) = &self.writing {
            tie.reader_done.cancel();
        }
        ended
    }

    /// Write what comes until the stream ends to `file`, then sync it,
    /// returning how many bytes came.
    pub async fn write_to(&mut self, mut file: std::fs::File) -> Result<u64> {
        let mut size = 0;
        while let Some(bytes) = self.next().await? {
            size += bytes.len() as u64;
            file = off_runtime::run(move || Ok(file.write_all(&bytes).map(|()| file)?)).await?;
        }
        off_runtime::run(move || Ok(file.sync_all()?)).await?;
        Ok(size)
    }

    /// Resolves once the stream's other side dropped it or the link ended;
    /// for a stream whose writer ended it, which writes nothing more after.
    pub async fn gone(&mut self) {
        self.frames.lock().await.ended().await
    }
}

/// Where an [`Outgoing`] writes: once the reply to its call went, the
/// call's stream.
enum Slot {
    Ready(FrameWriter),
    /// The reply has yet to go, and its writer then hands the stream on.
    Waiting(oneshot::Receiver<FrameWriter>),
    /// The stream closed before the reply went.
    Gone,
}

/// A stream this side writes: the answer to a call the other side made,
/// or what this side sends up a duplex call it made.
pub struct Outgoing {
    slot: Slot,
    link: Arc<Link>,
    /// The reading half of the stream of a call this side answers, which
    /// tells once the caller dropped the stream.
    watch: Option<Shared>,
    /// How far [`Self::end`] went, which decides what dropping it does.
    ending: Ending,
    /// What ties it to this side's reader of a duplex stream.
    tie: Option<Tie>,
}

impl Outgoing {
    /// Send `bytes`; failing once the reader stopped reading or the link
    /// closed.
    pub async fn write(&mut self, bytes: &[u8]) -> Result<()> {
        for chunk in bytes.chunks(CHUNK) {
            self.send_chunk(Chunk::of(chunk)).await?;
        }
        Ok(())
    }

    /// Send the contents of the file `path`, a chunk at a time.
    pub async fn write_file(&mut self, path: &Path) -> Result<()> {
        let path = path.to_owned();
        let mut input = off_runtime::run(move || {
            (std::fs::File::open(&path)).with_context(|| format!("open {}", path.display()))
        })
        .await?;
        loop {
            let (file, chunk) = off_runtime::run(move || {
                let mut chunk = vec![0; CHUNK];
                let read = input.read(&mut chunk)?;
                chunk.truncate(read);
                Ok((input, chunk))
            })
            .await?;
            if chunk.is_empty() {
                return Ok(());
            }
            input = file;
            self.write(&chunk).await?;
        }
    }

    async fn send_chunk(&mut self, chunk: Chunk) -> Result<()> {
        let link = self.link.clone();
        let sent = self.writer().await?.chunk(&chunk).await;
        sent.map_err(|_| anyhow!("{}", stopped(&link)))
    }

    /// The call's stream, once the reply went.
    async fn writer(&mut self) -> Result<&mut FrameWriter> {
        if let Slot::Waiting(handed) = &mut self.slot {
            self.slot = handed.await.map_or(Slot::Gone, Slot::Ready);
        }
        match &mut self.slot {
            Slot::Ready(writer) => Ok(writer),
            Slot::Waiting(_) | Slot::Gone => bail!("the stream closed before its reply went"),
        }
    }

    /// Resolves once the caller stopped reading the stream or the link
    /// ended, so that whatever feeds it stops too: for the answer to a
    /// duplex call, once this side's reader also read the caller's end or
    /// was dropped. Never for what this side sends up a duplex call.
    /// Cancelling it loses nothing.
    pub async fn closed(&mut self) {
        let Some(watch) = &self.watch else {
            return std::future::pending().await;
        };
        if let Some(tie) = &self.tie {
            tie.reader_done.cancelled().await;
        }
        watch.lock().await.ended().await
    }

    /// End what this side writes, with `error` when it failed. The answer
    /// to a call returns once the caller dropped the stream, as once it
    /// read the end, or after [`SILENCE`] in all: an answer that changed
    /// something holds its daemon operation until then. An end that cannot
    /// go, as after a write cancelled partway through a frame, or not by
    /// then, resets the stream, which the other direction of a duplex
    /// stream would otherwise keep open without it.
    pub async fn end(mut self, error: Option<String>) {
        self.ending = Ending::Partway;
        let watch = self.watch.take();
        let ending = async {
            let Ok(writer) = self.writer().await else {
                return true;
            };
            if writer.end(error.as_deref()).await.is_err() {
                return false;
            }
            if let Some(watch) = watch {
                writer.close().await;
                // A reader this side dropped reads no longer, so the
                // caller's going is heard here.
                if let Some(tie) = &self.tie {
                    tie.writer_gone.cancel();
                }
                watch.lock().await.ended().await;
            }
            true
        };
        let ended = tokio::time::timeout(SILENCE, ending).await;
        if !matches!(ended, Ok(true))
            && let Slot::Ready(writer) = &self.slot
        {
            writer.io().reset();
        }
        self.ending = Ending::Done;
    }
}

/// How far an [`Outgoing`]'s end went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    /// It has not begun.
    Not,
    /// It began, and was cancelled before it was done, so that what its
    /// reader gets of the end cannot be known.
    Partway,
    Done,
}

impl Drop for Outgoing {
    /// End a stream its writer left without ending it, as failed, in the
    /// background: on a duplex stream the other direction keeps the stream
    /// open, so the reader would otherwise wait for an end that never
    /// comes. Reset it instead when a frame or its end went only partway,
    /// or the end cannot go within [`SILENCE`].
    fn drop(&mut self) {
        if let Some(tie) = &self.tie {
            tie.writer_gone.cancel();
        }
        let partway = match self.ending {
            Ending::Done => return,
            Ending::Partway => true,
            Ending::Not => false,
        };
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let slot = std::mem::replace(&mut self.slot, Slot::Gone);
        runtime.spawn(async move {
            let mut writer = match slot {
                Slot::Ready(writer) => writer,
                Slot::Waiting(handed) => match handed.await {
                    Ok(writer) => writer,
                    Err(_) => return,
                },
                Slot::Gone => return,
            };
            let ended = match partway || writer.partway() {
                true => false,
                false => {
                    let ending = writer.end(Some("its writer stopped"));
                    matches!(tokio::time::timeout(SILENCE, ending).await, Ok(Ok(())))
                }
            };
            if !ended {
                writer.io().reset();
            }
        });
    }
}

/// Why writing failed on a stream of `link`.
fn stopped(link: &Link) -> String {
    match link.ended() {
        Some(reason) => reason.to_owned(),
        None => "the stream's reader stopped reading it".into(),
    }
}

/// A call's stream, as the side that answers it holds it until its answer
/// takes the ends it writes and reads.
pub struct Answering {
    exchange: Arc<Mutex<Exchange>>,
    link: Arc<Link>,
    /// The stream's writer, when nothing writes a reply first.
    #[cfg(any(test, feature = "test-support"))]
    ready: Option<FrameWriter>,
}

/// What the side that answers a call shares with the answer, until the
/// reply goes.
pub(crate) struct Exchange {
    /// What the caller writes after the call.
    reader: Option<Shared>,
    /// Who takes the stream's writer once the reply went.
    handed: Option<oneshot::Sender<FrameWriter>>,
    /// Whether the reply went.
    replied: bool,
}

fn lock(exchange: &Mutex<Exchange>) -> std::sync::MutexGuard<'_, Exchange> {
    exchange.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Answering {
    /// The answering of a call whose stream reads on with `reader`, and the
    /// exchange its reply goes by.
    pub(crate) fn new(reader: FrameReader, link: Arc<Link>) -> (Self, Arc<Mutex<Exchange>>) {
        let exchange = Arc::new(Mutex::new(Exchange {
            reader: Some(Arc::new(tokio::sync::Mutex::new(reader))),
            handed: None,
            replied: false,
        }));
        let answering = Self {
            exchange: exchange.clone(),
            link,
            #[cfg(any(test, feature = "test-support"))]
            ready: None,
        };
        (answering, exchange)
    }

    /// This side's ends of the call's stream: its writer, which writes once
    /// the reply went, and for a duplex call the reader of what the caller
    /// writes.
    pub fn streams(self, duplex: bool) -> (Outgoing, Option<Incoming>) {
        let (handed, slot) = oneshot::channel();
        let reader = {
            let mut exchange = lock(&self.exchange);
            if !exchange.replied {
                exchange.handed = Some(handed);
            }
            exchange.reader.take()
        };
        #[cfg(any(test, feature = "test-support"))]
        let slot = match self.ready {
            Some(writer) => Slot::Ready(writer),
            None => Slot::Waiting(slot),
        };
        #[cfg(not(any(test, feature = "test-support")))]
        let slot = Slot::Waiting(slot);
        let tie = duplex.then(Tie::default);
        let incoming = (reader.clone())
            .zip(tie.clone())
            .map(|(reader, tie)| Incoming::new(reader, self.link.clone(), Writing::Sibling(tie)));
        let outgoing = Outgoing {
            slot,
            link: self.link,
            watch: reader,
            ending: Ending::Not,
            tie,
        };
        (outgoing, incoming)
    }
}

impl Exchange {
    /// Take what is left once the reply went: who takes the writer, else
    /// the reader that tells when the caller is done.
    pub(crate) fn replied(
        exchange: &Mutex<Exchange>,
    ) -> (Option<oneshot::Sender<FrameWriter>>, Option<Shared>) {
        let mut exchange = lock(exchange);
        exchange.replied = true;
        (exchange.handed.take(), exchange.reader.take())
    }
}

/// A call's stream, as its caller holds it once the reply came.
pub struct Asked {
    pub reader: FrameReader,
    pub writer: FrameWriter,
    pub link: Arc<Link>,
}

impl Asked {
    /// The answer the other side writes after its reply.
    pub fn incoming(self) -> Incoming {
        let reader = Arc::new(tokio::sync::Mutex::new(self.reader));
        Incoming::new(
            reader,
            self.link,
            Writing::Kept {
                _writer: self.writer,
            },
        )
    }

    /// The answer the other side writes after its reply, and the writer of
    /// what this side sends up.
    pub fn duplex(self) -> (Incoming, Outgoing) {
        let tie = Tie::default();
        let outgoing = Outgoing {
            slot: Slot::Ready(self.writer),
            link: self.link.clone(),
            watch: None,
            ending: Ending::Not,
            tie: Some(tie.clone()),
        };
        let reader = Arc::new(tokio::sync::Mutex::new(self.reader));
        let writing = Writing::Sibling(tie);
        (Incoming::new(reader, self.link, writing), outgoing)
    }
}

/// A stream between two ends over memory, without a link: the caller's,
/// as it holds the call's stream once the reply came, and the answering
/// side's, whose writer writes at once.
#[cfg(any(test, feature = "test-support"))]
pub fn exchange() -> (Asked, Answering) {
    let (caller, answerer) = LinkStream::pair();
    let (reader, writer, link) = split(caller);
    let asked = Asked {
        reader,
        writer,
        link,
    };
    let (reader, writer, link) = split(answerer);
    let (mut answering, _) = Answering::new(reader, link);
    answering.ready = Some(writer);
    (asked, answering)
}

/// A stream between two ends over memory: its reader, and the writer that
/// answers.
#[cfg(any(test, feature = "test-support"))]
pub fn pair() -> (Incoming, Outgoing) {
    let (asked, answering) = exchange();
    let (outgoing, _) = answering.streams(false);
    (asked.incoming(), outgoing)
}

/// Write what `incoming` brings to `outgoing` until it ends, ending
/// `outgoing` as `incoming` ended; once no one reads `outgoing`, stop
/// reading `incoming`. Each chunk goes on as it came, compressed or not.
pub async fn relay(mut incoming: Incoming, mut outgoing: Outgoing) {
    let error = loop {
        let next = tokio::select! {
            next = incoming.next_chunk() => next,
            () = outgoing.closed() => return,
        };
        match next {
            Ok(Some(chunk)) => {
                if outgoing.send_chunk(chunk).await.is_err() {
                    return;
                }
            }
            Ok(None) => break None,
            Err(error) => break Some(format!("{error:#}")),
        }
    };
    outgoing.end(error).await;
}

#[cfg(test)]
mod tests;
