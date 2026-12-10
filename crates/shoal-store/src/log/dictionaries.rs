//! The dictionaries the log's bodies are compressed against: those this
//! release ships, which opening the store inserts, and those the store
//! keeps, which reads decompress with.
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use zstd::dict::{DecoderDictionary, EncoderDictionary};

use super::{EntryClass, frames};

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
    Shipped {
        id: 4,
        class: EntryClass::Edit,
        content: include_bytes!("dictionaries/edit-4.zdict"),
    },
    Shipped {
        id: 5,
        class: EntryClass::Usage,
        content: include_bytes!("dictionaries/usage-5.zdict"),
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
    /// `data` as one zstd frame against this dictionary.
    pub(super) fn compress(&'static self, data: &[u8]) -> Result<Vec<u8>> {
        frames::compress(self.id, &self.prepared, data)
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
pub(crate) fn insert_shipped(tx: &Connection) -> Result<()> {
    insert(tx, SHIPPED.iter())
}

/// The classes the log kept before core migration 464 let it keep usage:
/// those whose dictionaries the migrations before it insert.
pub(crate) const BEFORE_USAGE: &[EntryClass] =
    &[EntryClass::State, EntryClass::Journal, EntryClass::Edit];

/// [`insert_shipped`] for `classes` alone, for a core migration that runs
/// before a later one lets the table keep the other classes.
pub(crate) fn insert_shipped_of(tx: &Connection, classes: &[EntryClass]) -> Result<()> {
    insert(
        tx,
        (SHIPPED.iter()).filter(|shipped| classes.contains(&shipped.class)),
    )
}

fn insert<'a>(tx: &Connection, shipped: impl Iterator<Item = &'a Shipped>) -> Result<()> {
    for shipped in shipped {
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

/// Each dictionary a read decompressed with, prepared once for the
/// process, since an ID never names other content. Each is leaked, so a
/// thread's context refers to it: a store keeps few dictionaries.
static PREPARED: LazyLock<Mutex<HashMap<i64, &'static DecoderDictionary<'static>>>> =
    LazyLock::new(Mutex::default);

/// The dictionary `id`, prepared for decompression, loaded from `db` on
/// its first use in the process.
pub(super) fn prepared(db: &Connection, id: i64) -> Result<&'static DecoderDictionary<'static>> {
    let mut prepared = PREPARED.lock().unwrap();
    if let Some(dictionary) = prepared.get(&id) {
        return Ok(dictionary);
    }
    let content: Vec<u8> = (db.query_row(
        "SELECT content FROM dictionaries WHERE id=?1",
        [id],
        |row| row.get(0),
    ))
    .with_context(|| format!("read change log dictionary {id}"))?;
    let dictionary = &*Box::leak(Box::new(DecoderDictionary::copy(&content)));
    prepared.insert(id, dictionary);
    Ok(dictionary)
}
