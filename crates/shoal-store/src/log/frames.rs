//! The zstd frames the log keeps, compressed and decompressed with the
//! contexts each thread keeps: making a context costs more than a small
//! frame takes to compress.
use std::cell::RefCell;

use anyhow::{Context, Result, ensure};
use zstd::{
    bulk::{Compressor, Decompressor},
    dict::{DecoderDictionary, EncoderDictionary},
    zstd_safe::{self, CParameter},
};

thread_local! {
    // A context per dictionary that compresses, which the store's thread
    // alone uses: one per class.
    static COMPRESSORS: RefCell<Vec<(i64, Compressor<'static>)>> =
        const { RefCell::new(Vec::new()) };
    static DECOMPRESSOR: RefCell<Option<Decompressor<'static>>> = const { RefCell::new(None) };
}

/// `data` as one zstd frame against the dictionary `id`, which `prepared`
/// holds. The frame leaves out the dictionary's ID, which the log keeps
/// beside it.
pub(super) fn compress(
    id: i64,
    prepared: &'static EncoderDictionary<'static>,
    data: &[u8],
) -> Result<Vec<u8>> {
    COMPRESSORS.with_borrow_mut(|compressors| {
        let at = match compressors.iter().position(|(kept, _)| *kept == id) {
            Some(at) => at,
            None => {
                let mut compressor = Compressor::with_prepared_dictionary(prepared)?;
                compressor.set_parameter(CParameter::DictIdFlag(false))?;
                compressors.push((id, compressor));
                compressors.len() - 1
            }
        };
        (compressors[at].1.compress(data)).context("compress a change log frame")
    })
}

/// What `frame` holds, decompressed against `dictionary`, refusing more
/// than `limit` bytes before making room for them.
pub(super) fn decompress(
    frame: &[u8],
    dictionary: Option<&'static DecoderDictionary<'static>>,
    limit: usize,
) -> Result<Vec<u8>> {
    let size = zstd_safe::get_frame_content_size(frame)
        .ok()
        .flatten()
        .context("a zstd frame that does not say its size")?;
    ensure!(
        size <= limit as u64,
        "a zstd frame that claims {size} bytes, past the {limit} it may hold"
    );
    DECOMPRESSOR.with_borrow_mut(|kept| {
        let decompressor = match kept {
            Some(decompressor) => decompressor,
            None => kept.insert(Decompressor::new()?),
        };
        match dictionary {
            Some(dictionary) => decompressor.set_prepared_dictionary(dictionary)?,
            // An empty dictionary drops the one the context last used.
            None => decompressor.set_dictionary(&[])?,
        }
        (decompressor.decompress(frame, size as usize)).context("decompress a change log frame")
    })
}

#[cfg(test)]
mod tests;
