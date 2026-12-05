//! A body as the log stores it: MessagePack with named fields, compressed
//! on its own against its class's dictionary when that pays.
use anyhow::{Context, Result, ensure};
use rusqlite::Connection;
use serde::Serialize;

use shoal_core::config::machine::AppStore;

use super::{EntryClass, Header, dictionaries, frames};

/// A body shorter than this is stored raw: compressing it saves little.
pub(super) const COMPRESSED_FROM: usize = 256;

/// The most bytes a body holds. A write refuses a larger one, so every
/// entry it keeps reads back, and a read refuses a damaged frame that
/// claims more rather than allocate it. An app's entry, the largest record,
/// holds up to the app store's largest entry, and its other fields take far
/// less than a MiB.
pub(super) const LARGEST: usize = ((AppStore::MOST_ENTRY_MIB + 1) << 20) as usize;

/// A body as the log stores it, with what its header says of it.
pub(super) struct Stored {
    pub dictionary: Option<i64>,
    pub compressed: bool,
    pub bytes: Vec<u8>,
}

impl Stored {
    fn raw(bytes: Vec<u8>) -> Self {
        Self {
            dictionary: None,
            compressed: false,
            bytes,
        }
    }
}

/// `value` as an entry of `class` stores it: compressed against the
/// class's dictionary, unless it is short or does not shrink.
pub(super) fn encode<T: Serialize>(class: EntryClass, value: &T) -> Result<Stored> {
    store(class, packed(value)?)
}

/// `packed`, a body's MessagePack, as an entry of `class` stores it.
pub(super) fn store(class: EntryClass, packed: Vec<u8>) -> Result<Stored> {
    ensure_storable(packed.len())?;
    let Some(dictionary) = dictionaries::current(class) else {
        return Ok(Stored::raw(packed));
    };
    if packed.len() < COMPRESSED_FROM {
        return Ok(Stored::raw(packed));
    }
    let compressed = dictionary.compress(&packed)?;
    if compressed.len() >= packed.len() {
        return Ok(Stored::raw(packed));
    }
    Ok(Stored {
        dictionary: Some(dictionary.id),
        compressed: true,
        bytes: compressed,
    })
}

/// `value` as MessagePack with named fields, before any compression.
pub(super) fn packed<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    rmp_serde::to_vec_named(value).context("encode a change log entry's body")
}

/// Refuse a body of `length` bytes that a read would refuse.
pub(super) fn ensure_storable(length: usize) -> Result<()> {
    ensure!(
        length <= LARGEST,
        "a change log entry's body of {length} bytes is larger than {LARGEST}"
    );
    Ok(())
}

/// The MessagePack of the body `stored`, which the entry `header` names,
/// decompressed against the dictionary it names, which `db` keeps.
pub(super) fn decode(db: &Connection, header: &Header, stored: Vec<u8>) -> Result<Vec<u8>> {
    if !header.compressed {
        return Ok(stored);
    }
    let dictionary = (header.dictionary)
        .map(|id| dictionaries::prepared(db, id))
        .transpose()?;
    (frames::decompress(&stored, dictionary, LARGEST))
        .with_context(|| format!("decompress the body of entry {}", header.sequence))
}
