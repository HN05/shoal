//! Blocks: history entries packed together as one zstd frame against
//! their class's dictionary, and the rows of `log_blocks` that keep them.
use anyhow::{Context, Result};
use std::collections::BTreeMap;

use rusqlite::{Connection, Row, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_bytes::ByteBuf;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

use super::{
    EntryClass, Header, Order, Query, Sequence, bodies, dictionaries, frames,
    read::{Filter, Found, Kept},
};

/// The most bytes a block's frame holds once decompressed, which a write
/// refuses to pass and a read refuses to allocate. A block takes entries
/// until the next would take it past [`super::pack::FILLED_AT`], so a
/// larger one holds a single entry: a body of at most [`bodies::LARGEST`],
/// with a header far smaller.
const LARGEST: usize = 2 * bodies::LARGEST;

/// The most bytes an entry's MessagePack takes in a block beyond its body,
/// kind and key: the field names, the numbers and the lengths.
const HEADER_BYTES: usize = 96;

/// The entries of one space and class, which a block holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stream {
    pub space: Option<SpaceId>,
    pub class: EntryClass,
}

/// An entry as a block keeps it: its sequence number, what its header
/// holds beyond the block's [`Stream`], and its body as MessagePack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Packed {
    pub sequence: Sequence,
    pub at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<i64>,
    pub body: ByteBuf,
}

impl Packed {
    /// The most bytes the entry takes in a block before compression.
    pub(super) fn encoded_size(&self) -> usize {
        let text = |text: &Option<String>| text.as_ref().map_or(0, String::len);
        self.body.len() + text(&self.kind) + text(&self.key) + HEADER_BYTES
    }
}

/// A block as its row keeps it.
pub(super) struct Block {
    pub id: i64,
    pub stream: Stream,
    dictionary: i64,
    frame: Vec<u8>,
}

/// The columns [`Block::from_row`] reads, in its order.
const COLUMNS: &str = "id,space,class,dictionary,body";

impl Block {
    pub(super) fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            stream: Stream {
                space: row.get(1)?,
                class: row.get(2)?,
            },
            dictionary: row.get(3)?,
            frame: row.get(4)?,
        })
    }

    /// The entries the block holds, in sequence order, decompressed against
    /// the dictionary `db` keeps.
    pub(super) fn unpack(&self, db: &Connection) -> Result<Vec<Packed>> {
        let dictionary = dictionaries::prepared(db, self.dictionary)?;
        let packed = (frames::decompress(&self.frame, Some(dictionary), LARGEST))
            .with_context(|| format!("decompress change log block {}", self.id))?;
        rmp_serde::from_slice(&packed)
            .with_context(|| format!("decode change log block {}", self.id))
    }

    /// `entries`, which this block holds, as a read finds them.
    pub(super) fn found(&self, entries: Vec<Packed>) -> impl Iterator<Item = Found> + '_ {
        entries.into_iter().map(|packed| Found {
            header: Header {
                sequence: packed.sequence,
                at: packed.at,
                class: self.stream.class,
                kind: packed.kind,
                key: packed.key,
                space: self.stream.space.clone(),
                thread: packed.thread,
                dictionary: Some(self.dictionary),
                compressed: true,
                block: Some(self.id),
            },
            body: Some(Kept::Unpacked(packed.body.into_vec())),
        })
    }
}

/// Where a read meets a block: its ID and the sequence number of its entry
/// that comes first in the read's order.
pub(super) struct Start {
    pub id: i64,
    pub nearest: Sequence,
}

/// Where each block that may hold entries `query` returns meets the read,
/// in the read's order. The sort takes no block's body, which [`load`]
/// reads once a read needs the block.
pub(super) fn starts(db: &Connection, query: &Query) -> Result<Vec<Start>> {
    let mut filter = Filter::default();
    filter.add("last_sequence>?", query.after.get());
    if let Some(before) = query.before {
        filter.add("first_sequence<?", before.get());
    }
    filter.matching(
        query,
        "space=?",
        "class=?",
        "EXISTS(SELECT 1 FROM log_block_kinds WHERE block=log_blocks.id
            AND kind IN (SELECT value FROM json_each(?)))",
    );
    if let Some(since) = query.since {
        filter.add("last_at>=?", since.seconds());
    }
    if let Some(until) = query.until {
        filter.add("first_at<?", until.seconds());
    }
    let (nearest, order) = match query.order {
        Order::OldestFirst => ("first_sequence", "first_sequence"),
        Order::NewestFirst => ("last_sequence", "last_sequence DESC"),
    };
    let mut statement = db.prepare_cached(&format!(
        "SELECT id,{nearest} FROM log_blocks WHERE {} ORDER BY {order}",
        filter.conditions.join(" AND ")
    ))?;
    let starts = statement.query_map(params_from_iter(filter.values), |row| {
        Ok(Start {
            id: row.get(0)?,
            nearest: row.get(1)?,
        })
    })?;
    Ok(starts.collect::<rusqlite::Result<_>>()?)
}

/// Block `id`, with its frame.
pub(super) fn load(db: &Connection, id: i64) -> Result<Block> {
    let mut statement =
        db.prepare_cached(&format!("SELECT {COLUMNS} FROM log_blocks WHERE id=?1"))?;
    (statement.query_row([id], Block::from_row))
        .with_context(|| format!("read change log block {id}"))
}

/// The blocks whose ranges cover `sequence`, one of which may hold it.
pub(super) fn covering(db: &Connection, sequence: Sequence) -> Result<Vec<Block>> {
    let mut statement = db.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM log_blocks WHERE last_sequence>=?1 AND first_sequence<=?1"
    ))?;
    let blocks = statement.query_map([sequence], Block::from_row)?;
    Ok(blocks.collect::<rusqlite::Result<_>>()?)
}

/// Keep `entries` of `stream`, none of which another block or a row
/// keeps, in a new block.
pub(super) fn insert(tx: &Connection, stream: &Stream, entries: &[Packed]) -> Result<()> {
    let block = Framed::new(stream.class, entries)?;
    tx.execute(
        "INSERT INTO log_blocks(space,class,first_sequence,last_sequence,first_at,last_at,
                dictionary,body)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            stream.space,
            stream.class,
            block.first,
            block.last,
            block.first_at,
            block.last_at,
            block.dictionary,
            block.frame,
        ],
    )
    .context("insert a change log block")?;
    record_kinds(tx, tx.last_insert_rowid(), entries)
}

/// Write `block` again holding only `entries`, or delete it when they are
/// none.
pub(super) fn rewrite(tx: &Connection, block: &Block, entries: &[Packed]) -> Result<()> {
    if entries.is_empty() {
        return delete(tx, block.id);
    }
    tx.execute("DELETE FROM log_block_kinds WHERE block=?1", [block.id])?;
    let framed = Framed::new(block.stream.class, entries)?;
    tx.execute(
        "UPDATE log_blocks SET first_sequence=?2,last_sequence=?3,first_at=?4,last_at=?5,
                dictionary=?6,body=?7
            WHERE id=?1",
        params![
            block.id,
            framed.first,
            framed.last,
            framed.first_at,
            framed.last_at,
            framed.dictionary,
            framed.frame,
        ],
    )
    .context("write a change log block again")?;
    record_kinds(tx, block.id, entries)
}

pub(super) fn delete(tx: &Connection, id: i64) -> Result<()> {
    tx.prepare_cached("DELETE FROM log_blocks WHERE id=?1")?
        .execute([id])?;
    Ok(())
}

/// Record how many of `entries`, which the block `id` holds, are of each
/// kind.
fn record_kinds(tx: &Connection, id: i64, entries: &[Packed]) -> Result<()> {
    let mut kinds: BTreeMap<&str, i64> = BTreeMap::new();
    for kind in entries.iter().filter_map(|entry| entry.kind.as_deref()) {
        *kinds.entry(kind).or_default() += 1;
    }
    let mut inserting =
        tx.prepare_cached("INSERT INTO log_block_kinds(block,kind,entries) VALUES (?1,?2,?3)")?;
    for (kind, entries) in kinds {
        inserting.execute(params![id, kind, entries])?;
    }
    Ok(())
}

/// Entries framed as a block keeps them, with the ranges its row records.
struct Framed {
    first: Sequence,
    last: Sequence,
    first_at: UnixTime,
    last_at: UnixTime,
    dictionary: i64,
    frame: Vec<u8>,
}

impl Framed {
    /// `entries`, of `class`, nonempty and in sequence order, compressed
    /// against the class's dictionary.
    fn new(class: EntryClass, entries: &[Packed]) -> Result<Self> {
        let (Some(first), Some(last)) = (entries.first(), entries.last()) else {
            anyhow::bail!("a change log block holds at least one entry");
        };
        let dictionary = (dictionaries::current(class))
            .with_context(|| format!("no dictionary compresses {class} entries"))?;
        let packed = rmp_serde::to_vec_named(entries).context("encode a change log block")?;
        anyhow::ensure!(
            packed.len() <= LARGEST,
            "a change log block of {} bytes is larger than a read accepts",
            packed.len()
        );
        let at = entries.iter().map(|entry| entry.at);
        Ok(Self {
            first: first.sequence,
            last: last.sequence,
            first_at: at.clone().min().unwrap_or(first.at),
            last_at: at.max().unwrap_or(last.at),
            dictionary: dictionary.id,
            frame: dictionary.compress(&packed)?,
        })
    }
}
