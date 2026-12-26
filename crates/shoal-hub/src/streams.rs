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
    time::UnixTime,
};

pub(crate) type FrameReader = frames::Reader<StreamReader>;
pub(crate) type FrameWriter = frames::Writer<StreamWriter>;

type Shared = Arc<tokio::sync::Mutex<FrameReader>>;

pub(crate) fn split(stream: LinkStream) -> (FrameReader, FrameWriter, Arc<Link>) {
    let link = stream.link().clone();
    let (read, write) = stream.split();
    (frames::Reader::new(read), frames::Writer::new(write), link)
}

pub struct Incoming {
    frames: Shared,
    link: Arc<Link>,
    writing: Writing,
    ended: bool,
}

enum Writing {
    /// The writing half keeps the stream open while the caller reads.
    Kept {
        _writer: FrameWriter,
    },
    Sibling(Tie),
}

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
    /// Reads on in the background while this side's own writer keeps the
    /// stream open, so that the other side's writer never waits on a full window.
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

    /// Cancelling it, as `tokio::select!` does, loses nothing.
    pub async fn next(&mut self) -> Result<Option<Vec<u8>>> {
        self.next_chunk().await?.map(Chunk::open).transpose()
    }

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

    pub async fn write_to(&mut self, mut file: std::fs::File) -> Result<u64> {
        let mut size = 0;
        while let Some(bytes) = self.next().await? {
            size += bytes.len() as u64;
            file = off_runtime::run(move || Ok(file.write_all(&bytes).map(|()| file)?)).await?;
        }
        off_runtime::run(move || Ok(file.sync_all()?)).await?;
        Ok(size)
    }

    /// When this side last heard the other on the stream's link.
    pub(crate) fn heard(&self) -> UnixTime {
        self.link.heard_at()
    }

    pub async fn gone(&mut self) {
        self.frames.lock().await.ended().await
    }
}

enum Slot {
    Ready(FrameWriter),
    Waiting(oneshot::Receiver<FrameWriter>),
    Gone,
}

pub struct Outgoing {
    slot: Slot,
    link: Arc<Link>,
    watch: Option<Shared>,
    ending: Ending,
    tie: Option<Tie>,
}

impl Outgoing {
    pub async fn write(&mut self, bytes: &[u8]) -> Result<()> {
        for chunk in bytes.chunks(CHUNK) {
            self.send_chunk(Chunk::of(chunk)).await?;
        }
        Ok(())
    }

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

    async fn writer(&mut self) -> Result<&mut FrameWriter> {
        if let Slot::Waiting(handed) = &mut self.slot {
            self.slot = handed.await.map_or(Slot::Gone, Slot::Ready);
        }
        match &mut self.slot {
            Slot::Ready(writer) => Ok(writer),
            Slot::Waiting(_) | Slot::Gone => bail!("the stream closed before its reply went"),
        }
    }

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

    /// Waits at most [`SILENCE`], since an answer that changed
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    Not,
    /// Cancelled before it was done, so what its
    /// reader gets of the end cannot be known.
    Partway,
    Done,
}

impl Drop for Outgoing {
    /// On a duplex stream the other direction keeps the stream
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

fn stopped(link: &Link) -> String {
    match link.ended() {
        Some(reason) => reason.to_owned(),
        None => "the stream's reader stopped reading it".into(),
    }
}

pub struct Answering {
    exchange: Arc<Mutex<Exchange>>,
    link: Arc<Link>,
    #[cfg(any(test, feature = "test-support"))]
    ready: Option<FrameWriter>,
}

pub(crate) struct Exchange {
    reader: Option<Shared>,
    handed: Option<oneshot::Sender<FrameWriter>>,
    replied: bool,
}

fn lock(exchange: &Mutex<Exchange>) -> std::sync::MutexGuard<'_, Exchange> {
    exchange.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Answering {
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
    pub(crate) fn replied(
        exchange: &Mutex<Exchange>,
    ) -> (Option<oneshot::Sender<FrameWriter>>, Option<Shared>) {
        let mut exchange = lock(exchange);
        exchange.replied = true;
        (exchange.handed.take(), exchange.reader.take())
    }
}

pub struct Asked {
    pub reader: FrameReader,
    pub writer: FrameWriter,
    pub link: Arc<Link>,
}

impl Asked {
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

#[cfg(any(test, feature = "test-support"))]
pub fn pair() -> (Incoming, Outgoing) {
    let (asked, answering) = exchange();
    let (outgoing, _) = answering.streams(false);
    (asked.incoming(), outgoing)
}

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
