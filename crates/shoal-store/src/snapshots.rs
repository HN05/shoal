//! Snapshots: every live record at one sequence number, in rows of
//! `snapshots` that each hold a part of a kind's records, compressed with
//! zstd on its own, with the version of the kind's schema that wrote it. `docs/design/daemon.md`, under
//! Snapshots, says when the store takes one.
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde_bytes::ByteBuf;

use crate::kinds::Key;
use crate::log::Sequence;
use crate::state::State;
use crate::store::Taken;

/// The zstd level a snapshot's rows take: the store takes few snapshots,
/// and each is read once per start.
const LEVEL: i32 = 9;

/// The most bytes a snapshot's row holds once decompressed, which a read
/// refuses to pass rather than allocate.
const LARGEST: usize = 1 << 40;

/// The latest snapshot, as its rows keep it.
pub(crate) struct Snapshot {
    pub sequence: Sequence,
    pub kinds: Vec<KindRecords>,
}

/// One kind's records in a snapshot, each as MessagePack under its key.
pub(crate) struct KindRecords {
    pub kind: String,
    pub version: i64,
    pub records: Vec<(Key, Vec<u8>)>,
}

/// The most bytes of encoded records a part holds before compression,
/// beyond its last record. A part stays far below SQLite's limit on a
/// value, a billion bytes, even with the largest record a body holds.
const PART_BYTES: usize = 64 << 20;

/// A snapshot ready to insert: its rows compressed.
pub(crate) struct Built {
    pub sequence: Sequence,
    rows: Vec<Row>,
}

/// One part of a kind's records, compressed.
struct Row {
    kind: String,
    part: usize,
    version: i64,
    records: Vec<u8>,
}

impl Built {
    /// The bytes its rows take.
    pub fn bytes(&self) -> u64 {
        self.rows.iter().map(|row| row.records.len() as u64).sum()
    }
}

/// The snapshot of `state`, built off the store's thread: it encodes and
/// compresses every record.
pub(crate) fn build(state: &State) -> Result<Built> {
    build_in_parts(state, PART_BYTES)
}

/// [`build`] with parts of at most `most` bytes of encoded records beyond
/// their last one.
fn build_in_parts(state: &State, most: usize) -> Result<Built> {
    let mut rows = Vec::new();
    for records in state.kinds() {
        let info = records.info;
        let encoded = (records.iter())
            .map(|(key, record)| Ok((key.as_str().to_owned(), ByteBuf::from(info.encode(record)?))))
            .collect::<Result<Vec<_>>>()?;
        for (part, records) in parts(&encoded, most).into_iter().enumerate() {
            rows.push(Row {
                kind: info.name().to_owned(),
                part,
                version: info.schema().version,
                records: compress(records)?,
            });
        }
    }
    Ok(Built {
        sequence: state.sequence(),
        rows,
    })
}

/// `encoded` in runs that each end at the record that takes them past
/// `most` bytes, and one empty run for a kind without records, so the
/// snapshot keeps its version.
fn parts(encoded: &[(String, ByteBuf)], most: usize) -> Vec<&[(String, ByteBuf)]> {
    let mut parts = Vec::new();
    let (mut start, mut bytes) = (0, 0);
    for (at, (key, body)) in encoded.iter().enumerate() {
        bytes += key.len() + body.len();
        if bytes > most {
            parts.push(&encoded[start..=at]);
            (start, bytes) = (at + 1, 0);
        }
    }
    if start < encoded.len() || parts.is_empty() {
        parts.push(&encoded[start..]);
    }
    parts
}

fn compress(records: &[(String, ByteBuf)]) -> Result<Vec<u8>> {
    let packed = rmp_serde::to_vec(records).context("encode a snapshot's row")?;
    zstd::bulk::compress(&packed, LEVEL).context("compress a snapshot's row")
}

/// Insert `built` in `tx` as the latest snapshot, replacing the older
/// ones, and say whether it did: a snapshot taken at a later sequence
/// number keeps its place.
pub(crate) fn insert(tx: &Connection, built: &Built) -> Result<bool> {
    let newer = crate::exists(
        tx,
        "SELECT 1 FROM snapshots WHERE sequence>?1",
        [built.sequence],
    )?;
    if newer {
        return Ok(false);
    }
    tx.execute("DELETE FROM snapshots", [])?;
    let mut statement = tx.prepare_cached(
        "INSERT INTO snapshots(sequence,kind,part,version,records) VALUES (?1,?2,?3,?4,?5)",
    )?;
    for row in &built.rows {
        let part = row.part as i64;
        let values = params![built.sequence, row.kind, part, row.version, row.records];
        (statement.execute(values))
            .with_context(|| format!("insert part {part} of the snapshot of {}", row.kind))?;
    }
    Ok(true)
}

/// The latest snapshot `db` keeps.
pub(crate) fn latest(db: &Connection) -> Result<Option<Snapshot>> {
    let mut statement = db.prepare_cached(
        "SELECT sequence,kind,version,records FROM snapshots
            WHERE sequence=(SELECT max(sequence) FROM snapshots) ORDER BY kind,part",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, Sequence>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, Vec<u8>>(3)?,
        ))
    })?;
    let mut snapshot: Option<Snapshot> = None;
    for row in rows {
        let (sequence, kind, version, compressed) = row?;
        let records =
            decompress(&compressed).with_context(|| format!("read the snapshot of {kind}"))?;
        let snapshot = snapshot.get_or_insert_with(|| Snapshot {
            sequence,
            kinds: Vec::new(),
        });
        match snapshot.kinds.last_mut() {
            Some(last) if last.kind == kind => last.records.extend(records),
            _ => snapshot.kinds.push(KindRecords {
                kind,
                version,
                records,
            }),
        }
    }
    Ok(snapshot)
}

fn decompress(compressed: &[u8]) -> Result<Vec<(Key, Vec<u8>)>> {
    let size = zstd::zstd_safe::get_frame_content_size(compressed)
        .ok()
        .flatten()
        .context("a snapshot's row that does not say its size")?;
    anyhow::ensure!(
        size <= LARGEST as u64,
        "a snapshot's row claims {size} bytes"
    );
    let packed = zstd::bulk::decompress(compressed, size as usize)?;
    let records: Vec<(String, ByteBuf)> = rmp_serde::from_slice(&packed)?;
    Ok((records.into_iter())
        .map(|(key, body)| (Key::new(key), body.into_vec()))
        .collect())
}

/// The latest snapshot's sequence number and the bytes its rows take, or
/// [`Taken::NONE`] without one.
pub(crate) fn taken(db: &Connection) -> Result<Taken> {
    let (sequence, bytes): (Option<Sequence>, i64) = db.query_row(
        "SELECT max(sequence), COALESCE(sum(length(records)), 0) FROM snapshots
            WHERE sequence=(SELECT max(sequence) FROM snapshots)",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(Taken {
        sequence: sequence.unwrap_or(Sequence::START),
        bytes: bytes as u64,
    })
}

#[cfg(test)]
mod tests;
