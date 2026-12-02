//! The dictionaries the log's bodies are compressed against: those this
//! release ships, which opening the store inserts, and those the store
//! keeps, which reads decompress with.
use std::{
    collections::{HashMap, hash_map::Entry},
    sync::LazyLock,
};

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use zstd::{
    bulk::Compressor,
    dict::{DecoderDictionary, EncoderDictionary},
    zstd_safe::CParameter,
};

use super::EntryClass;
use crate::Write;

/// A dictionary this release ships.
struct Shipped {
    id: i64,
    class: EntryClass,
    content: &'static [u8],
}

/// Every dictionary this release ships, the newest of each class last,
/// which compresses that class's new bodies. A new one, which
/// `scripts/train_log_dictionaries.py` trains, takes an ID no release
/// shipped, since a store keeps each dictionary an entry names.
const SHIPPED: &[Shipped] = &[
    Shipped {
        id: 1,
        class: EntryClass::State,
        content: include_bytes!("dictionaries/state-1.zdict"),
    },
    Shipped {
        id: 2,
        class: EntryClass::Journal,
        content: include_bytes!("dictionaries/journal-2.zdict"),
    },
    Shipped {
        id: 3,
        class: EntryClass::Edit,
        content: include_bytes!("dictionaries/edit-3.zdict"),
    },
];

/// zstd's level for new bodies: its default, which compresses fast enough
/// for the store's thread.
const LEVEL: i32 = zstd::DEFAULT_COMPRESSION_LEVEL;

/// The dictionary that compresses a class's new bodies, prepared once.
pub(super) struct Current {
    pub id: i64,
    prepared: EncoderDictionary<'static>,
}

impl Current {
    /// `data` as one zstd frame against this dictionary. The frame leaves
    /// out the dictionary's ID, which the entry's header holds.
    pub(super) fn compress(&self, data: &[u8]) -> Result<Vec<u8>> {
        let mut compressor = Compressor::with_prepared_dictionary(&self.prepared)?;
        compressor.set_parameter(CParameter::DictIdFlag(false))?;
        compressor
            .compress(data)
            .context("compress a change log entry's body")
    }
}

static CURRENT: LazyLock<Vec<(EntryClass, Current)>> = LazyLock::new(|| {
    let mut current: Vec<(EntryClass, Current)> = Vec::new();
    for shipped in SHIPPED {
        let prepared = Current {
            id: shipped.id,
            prepared: EncoderDictionary::copy(shipped.content, LEVEL),
        };
        current.retain(|(class, _)| *class != shipped.class);
        current.push((shipped.class, prepared));
    }
    current
});

/// The dictionary that compresses `class`'s new bodies, if one ships.
pub(super) fn current(class: EntryClass) -> Option<&'static Current> {
    (CURRENT.iter())
        .find(|(shipped, _)| *shipped == class)
        .map(|(_, current)| current)
}

/// Insert each dictionary this release ships that `tx`'s store lacks. A
/// kept one under a shipped ID must hold the same content, since entries
/// name it by that ID.
pub(crate) fn insert_shipped(tx: &Write<'_>) -> Result<()> {
    for shipped in SHIPPED {
        let kept: Option<Vec<u8>> = (tx.query_row(
            "SELECT content FROM dictionaries WHERE id=?1",
            [shipped.id],
            |row| row.get(0),
        ))
        .optional()?;
        match kept {
            Some(kept) => ensure!(
                kept == shipped.content,
                "the state database keeps another dictionary {} than this Shoal version ships",
                shipped.id
            ),
            None => {
                tx.execute(
                    "INSERT INTO dictionaries(id,class,content) VALUES (?1,?2,?3)",
                    params![shipped.id, shipped.class, shipped.content],
                )?;
            }
        }
    }
    Ok(())
}

/// The dictionaries a read decompresses with, each loaded from the store
/// once.
#[derive(Default)]
pub(super) struct Loaded(HashMap<i64, DecoderDictionary<'static>>);

impl Loaded {
    /// The dictionary `id`, loaded from `db` on its first use.
    pub(super) fn get(&mut self, db: &Connection, id: i64) -> Result<&DecoderDictionary<'static>> {
        let vacant = match self.0.entry(id) {
            Entry::Occupied(loaded) => return Ok(loaded.into_mut()),
            Entry::Vacant(vacant) => vacant,
        };
        let content: Vec<u8> = (db.query_row(
            "SELECT content FROM dictionaries WHERE id=?1",
            [id],
            |row| row.get(0),
        ))
        .with_context(|| format!("read change log dictionary {id}"))?;
        Ok(vacant.insert(DecoderDictionary::copy(&content)))
    }
}
