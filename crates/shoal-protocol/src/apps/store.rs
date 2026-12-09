//! The app store: entries of bytes that each app keeps under keys of its
//! own. Shoal never reads an entry's bytes. A write or deletion names the
//! revision it replaces, so a stale one is refused instead of overwriting
//! another change.
use std::{fmt, str::FromStr};

use anyhow::{Context as _, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::{states, text_key};

use crate::{protocol::MAX_FRAME, time::UnixTime};

states! {
    AppScope {
        Shared => "shared",
        Device => "device",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntryKey(String);

impl EntryKey {
    pub const MAX: usize = 512;

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for EntryKey {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        ensure!(
            !text.is_empty() && text.len() <= Self::MAX,
            "an entry's key takes 1 to {} bytes",
            Self::MAX
        );
        ensure!(
            !text.contains(char::is_control),
            "an entry's key has no control characters: {text:?}"
        );
        ensure!(
            text.split('/')
                .all(|segment| !matches!(segment, "" | "." | "..")),
            "an entry's key is segments separated by single slashes, none . or ..: {text:?}"
        );
        Ok(Self(text.to_owned()))
    }
}

impl fmt::Display for EntryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

text_key!(EntryKey);

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct KeyPrefix(String);

impl KeyPrefix {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn covers(&self, key: &EntryKey) -> bool {
        key.as_str().starts_with(&self.0)
    }
}

impl FromStr for KeyPrefix {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        ensure!(
            text.len() <= EntryKey::MAX,
            "a key prefix takes at most {} bytes",
            EntryKey::MAX
        );
        ensure!(
            !text.contains(char::is_control),
            "a key prefix has no control characters: {text:?}"
        );
        Ok(Self(text.to_owned()))
    }
}

impl fmt::Display for KeyPrefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

text_key!(KeyPrefix);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContentType(String);

impl ContentType {
    pub const MAX: usize = 255;

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for ContentType {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        ensure!(
            !text.is_empty() && text.len() <= Self::MAX,
            "a content type takes 1 to {} bytes",
            Self::MAX
        );
        ensure!(
            text.bytes().all(|byte| (b' '..=b'~').contains(&byte)),
            "a content type is printable ASCII: {text:?}"
        );
        Ok(Self(text.to_owned()))
    }
}

impl fmt::Display for ContentType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

text_key!(ContentType);

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct Revision(pub u64);

impl fmt::Display for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Entry {
    pub key: EntryKey,
    pub content_type: ContentType,
    pub revision: Revision,
    pub size: u64,
    pub updated_at: UnixTime,
}

impl Entry {
    pub const MOST_MIB: u64 = 128;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub entry: Entry,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Write {
    pub key: EntryKey,
    pub content_type: ContentType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<Revision>,
}

/// The most bytes of an entry one piece carries, so that a piece in base64
/// fits a frame.
const PIECE_BYTES: usize = MAX_FRAME / 4 * 3 / 2;

/// A piece of an entry as a read sends it, in order: the entry, then its
/// bytes in base64 pieces that each fit a frame.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EntryPiece {
    Entry(Entry),
    Bytes(String),
}

impl EntryPiece {
    pub fn split(stored: Stored) -> Vec<Self> {
        let bytes =
            (stored.bytes.chunks(PIECE_BYTES)).map(|chunk| Self::Bytes(BASE64.encode(chunk)));
        std::iter::once(Self::Entry(stored.entry))
            .chain(bytes)
            .collect()
    }

    pub fn join(pieces: Vec<Self>) -> Result<Option<Stored>> {
        let mut pieces = pieces.into_iter();
        let Some(first) = pieces.next() else {
            return Ok(None);
        };
        let Self::Entry(entry) = first else {
            anyhow::bail!("an entry's pieces start with the entry");
        };
        let mut bytes = Vec::new();
        for piece in pieces {
            let Self::Bytes(piece) = piece else {
                anyhow::bail!("an entry's pieces hold one entry");
            };
            (bytes.extend(
                BASE64
                    .decode(piece)
                    .context("an invalid piece of an entry")?,
            ));
        }
        ensure!(
            bytes.len() as u64 == entry.size,
            "the entry {} holds {} bytes, not the {} it came with",
            entry.key,
            entry.size,
            bytes.len()
        );
        Ok(Some(Stored { entry, bytes }))
    }
}

/// A piece of the bytes a write sends after the daemon took its request,
/// in base64, at most [`AppData::BYTES`] bytes each.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct AppData(pub String);

impl AppData {
    pub const BYTES: usize = PIECE_BYTES;

    pub fn split(bytes: &[u8]) -> impl Iterator<Item = Self> + '_ {
        (bytes.chunks(Self::BYTES)).map(|chunk| Self(BASE64.encode(chunk)))
    }

    pub fn bytes(&self) -> Result<Vec<u8>> {
        let bytes = BASE64
            .decode(&self.0)
            .context("an invalid piece of a write")?;
        ensure!(
            bytes.len() <= Self::BYTES,
            "a piece of a write holds at most {} bytes",
            Self::BYTES
        );
        Ok(bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Written(Entry),
    Deleted(EntryKey),
}

#[cfg(test)]
mod tests;
