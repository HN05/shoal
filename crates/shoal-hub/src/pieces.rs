//! Messages of a link too large for one frame, which go as
//! [`Frame::Piece`]s.
use std::{
    collections::HashMap,
    sync::atomic::{AtomicU64, Ordering},
};

use anyhow::{Context as _, Result, ensure};
use shoal_protocol::{encoding, hub::link::Frame};

use crate::transport::Sender;

/// The most MessagePack one piece carries, so that a piece, sealed, stays
/// well within a frame.
const PIECE_BYTES: usize = 4 << 20;

/// The most a message put back together from pieces may hold.
const MESSAGE_BYTES: usize = 256 << 20;

/// The number of the next message sent in pieces.
static NEXT: AtomicU64 = AtomicU64::new(1);

/// Send `frame`, in pieces when it is too large for one, and with
/// `written` return once its last frame is written.
pub async fn send(sender: &Sender, frame: &Frame, written: bool) -> Result<()> {
    let frames = split(frame, PIECE_BYTES)?;
    let last = frames.len() - 1;
    for (index, frame) in frames.iter().enumerate() {
        match written && index == last {
            true => sender.send_written(frame).await?,
            false => sender.send(frame).await?,
        }
    }
    Ok(())
}

/// The frames that carry `frame`: itself, or pieces of its MessagePack of
/// at most `bytes` each.
fn split(frame: &Frame, bytes: usize) -> Result<Vec<Frame>> {
    let encoded = encoding::encode(frame).context("write a hub link frame")?;
    if encoded.len() <= bytes {
        return Ok(vec![frame.clone()]);
    }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let last = encoded.len().div_ceil(bytes) - 1;
    let pieces = (encoded.chunks(bytes).enumerate())
        .map(|(index, data)| Frame::Piece {
            id,
            data: data.to_vec(),
            more: index < last,
        })
        .collect();
    Ok(pieces)
}

/// The messages the other side is sending in pieces, as far as they came.
#[derive(Default)]
pub struct Assembly(HashMap<u64, Vec<u8>>);

impl Assembly {
    /// Take the piece `data` of the message `id`, and the message once it is
    /// whole: the last piece came, `more` false.
    pub fn take(&mut self, id: u64, data: Vec<u8>, more: bool) -> Result<Option<Frame>> {
        let message = self.0.entry(id).or_default();
        message.extend(data);
        ensure!(
            message.len() <= MESSAGE_BYTES,
            "a hub link message outgrew {MESSAGE_BYTES} bytes"
        );
        if more {
            return Ok(None);
        }
        let message = self.0.remove(&id).unwrap_or_default();
        let frame = encoding::decode(&message).context("read a hub link message")?;
        Ok(Some(frame))
    }
}

#[cfg(test)]
mod tests;
