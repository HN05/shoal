//! Compressing what crosses a hub link: each frame or stream chunk alone,
//! with zstd against a dictionary built into the binary.
//! `docs/design/hub.md` says what the link compresses and why that is safe.
use std::{cell::RefCell, sync::LazyLock};

use anyhow::{Context as _, Result, ensure};
use zstd::{
    bulk::{Compressor, Decompressor},
    dict::{DecoderDictionary, EncoderDictionary},
    zstd_safe,
};

/// The dictionary, trained from the link messages the tests build by
/// `scripts/train_link_dictionary.py`. Both sides of a link run the same
/// release, so they hold the same one.
const DICTIONARY: &[u8] = include_bytes!("compression/link.dict");

/// The fewest bytes worth compressing: below them, zstd's own header and
/// the context it costs outweigh what it saves.
const SMALLEST: usize = 256;

/// What a compressor compresses, which sets its level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A message, small and sent once, at level 3.
    Message,
    /// A stream's chunk, at level 1, so that a stream keeps its pace.
    Chunk,
}

static MESSAGES: LazyLock<EncoderDictionary<'static>> =
    LazyLock::new(|| EncoderDictionary::copy(DICTIONARY, 3));
static CHUNKS: LazyLock<EncoderDictionary<'static>> =
    LazyLock::new(|| EncoderDictionary::copy(DICTIONARY, 1));
static DECODING: LazyLock<DecoderDictionary<'static>> =
    LazyLock::new(|| DecoderDictionary::copy(DICTIONARY));

thread_local! {
    // Each thread keeps its contexts, which cost more to make than a small
    // frame costs to compress.
    static MESSAGE_CONTEXT: RefCell<Option<Compressor<'static>>> =
        RefCell::new(Compressor::with_prepared_dictionary(&MESSAGES).ok());
    static CHUNK_CONTEXT: RefCell<Option<Compressor<'static>>> =
        RefCell::new(Compressor::with_prepared_dictionary(&CHUNKS).ok());
    static DECOMPRESSOR: RefCell<Option<Decompressor<'static>>> =
        RefCell::new(Decompressor::with_prepared_dictionary(&DECODING).ok());
}

/// `bytes` compressed as `kind`; none when they are too few to compress or
/// compress to no fewer, so that they go as they are.
pub fn compress(bytes: &[u8], kind: Kind) -> Option<Vec<u8>> {
    if bytes.len() < SMALLEST {
        return None;
    }
    let context = match kind {
        Kind::Message => &MESSAGE_CONTEXT,
        Kind::Chunk => &CHUNK_CONTEXT,
    };
    let compressed =
        context.with_borrow_mut(|compressor| compressor.as_mut()?.compress(bytes).ok())?;
    (compressed.len() < bytes.len()).then_some(compressed)
}

/// The bytes `compressed` holds, which [`compress`] wrote, refusing more
/// than `limit` of them before making room for them.
pub fn decompress(compressed: &[u8], limit: usize) -> Result<Vec<u8>> {
    let size = zstd_safe::get_frame_content_size(compressed)
        .ok()
        .flatten()
        .context("compressed bytes on a hub link that do not say their size")?;
    ensure!(
        size <= limit as u64,
        "compressed bytes on a hub link that hold {size} bytes, past the {limit} they may"
    );
    DECOMPRESSOR.with_borrow_mut(|decompressor| {
        let decompressor = (decompressor.as_mut()).context("could not make a zstd context")?;
        (decompressor.decompress(compressed, size as usize))
            .context("compressed bytes on a hub link that do not decompress")
    })
}

#[cfg(debug_assertions)]
pub mod samples;

#[cfg(test)]
pub(crate) mod tests;
