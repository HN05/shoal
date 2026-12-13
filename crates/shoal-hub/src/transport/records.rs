use std::{
    io,
    pin::Pin,
    task::{Context, Poll, ready},
};

use anyhow::{Context as _, Result, bail};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    sync::mpsc,
};
use tokio_util::sync::PollSender;

use super::{Channel, Out, Payload, Reader, Writer, excerpt};
use crate::sealing::Opener;

pub const RECORD: usize = 64 << 10;

/// A flush sends what was written since
/// the last record as a record of its own, so a write waits for no later
/// one.
pub struct Records {
    incoming: mpsc::Receiver<Result<Payload>>,
    opener: Opener,
    read: Vec<u8>,
    taken: usize,
    outgoing: PollSender<Out>,
    written: Vec<u8>,
    _reader: Reader,
    writer: Writer,
    shut: bool,
}

impl Channel {
    pub fn into_records(self) -> Result<Records> {
        let Self {
            incoming,
            outgoing,
            opener,
            _reader,
            writer,
            ..
        } = self;
        Ok(Records {
            incoming,
            opener: opener.context("the hub link is not sealed")?,
            read: Vec::new(),
            taken: 0,
            outgoing: PollSender::new(outgoing),
            written: Vec::new(),
            _reader,
            writer,
            shut: false,
        })
    }
}

impl Records {
    fn open(&mut self, payload: Result<Payload>) -> Result<Vec<u8>> {
        match payload? {
            Payload::Binary(sealed) => self.opener.open(sealed),
            Payload::Text(text) => {
                bail!("an unsealed frame on a sealed hub link: {}", excerpt(&text))
            }
        }
    }

    fn poll_send(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if self.written.is_empty() {
            return Poll::Ready(Ok(()));
        }
        ready!(self.outgoing.poll_reserve(cx)).map_err(|_| closed())?;
        let record = std::mem::take(&mut self.written);
        (self.outgoing.send_item(Out::Record(record))).map_err(|_| closed())?;
        Poll::Ready(Ok(()))
    }
}

fn closed() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "the link closed")
}

impl AsyncRead for Records {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        while this.taken == this.read.len() {
            let Some(payload) = ready!(this.incoming.poll_recv(cx)) else {
                return Poll::Ready(Ok(()));
            };
            this.read = this.open(payload).map_err(io::Error::other)?;
            this.taken = 0;
        }
        let count = buf.remaining().min(this.read.len() - this.taken);
        buf.put_slice(&this.read[this.taken..this.taken + count]);
        this.taken += count;
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Records {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if this.written.len() >= RECORD {
            ready!(this.poll_send(cx))?;
        }
        let count = buf.len().min(RECORD - this.written.len());
        this.written.extend_from_slice(&buf[..count]);
        Poll::Ready(Ok(count))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.get_mut().poll_send(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.shut {
            return Poll::Ready(Ok(()));
        }
        ready!(this.poll_send(cx))?;
        this.outgoing.close();
        let _ = ready!(Pin::new(&mut this.writer.0).poll(cx));
        this.shut = true;
        Poll::Ready(Ok(()))
    }
}

#[cfg(test)]
mod tests;
