//! Reading a session's files: from where a follow read to, as the tool
//! wrote them, unread.
use std::{
    fs::File,
    io::{Read as _, Seek as _, SeekFrom},
    ops::Range,
    path::Path,
};

use shoal_protocol::{protocol::MAX_FRAME, transcripts::ReadTo};

/// What fits in a frame in base64, with room for the rest of the frame and
/// the file's path.
pub const CHUNK: usize = (MAX_FRAME - (8 << 10)) / 4 * 3;

/// How much of a file a search for a line start reads at a time.
const BLOCK: u64 = 64 << 10;

#[derive(Debug, PartialEq, Eq)]
pub struct Gained {
    pub offset: u64,
    /// The file's length when they were read.
    pub size: u64,
    pub bytes: Vec<u8>,
    /// The file was written anew, shorter than `seen` says it was read, so
    /// it comes again from 0.
    pub rewritten: bool,
}

/// Up to [`CHUNK`] bytes from where `seen` says it was read to, or from 0
/// where the file is now shorter, as one its tool wrote again.
pub fn read_from(path: &Path, seen: ReadTo) -> std::io::Result<Gained> {
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    let rewritten = size < seen.offset.max(seen.size);
    let offset = match rewritten {
        true => 0,
        false => seen.offset,
    };
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::with_capacity(CHUNK);
    file.take(CHUNK as u64).read_to_end(&mut bytes)?;
    Ok(Gained {
        offset,
        size,
        bytes,
        rewritten,
    })
}

/// [`read_from`] where `seen` says the file was read to, and from where a
/// follow with `tail` starts a file it has not read.
pub fn read_on(path: &Path, seen: Option<ReadTo>, tail: Option<u64>) -> std::io::Result<Gained> {
    let seen = match (seen, tail) {
        (Some(seen), _) => seen,
        (None, Some(tail)) => {
            let start = tail_start(path, tail)?;
            ReadTo {
                offset: start,
                size: start,
            }
        }
        (None, None) => ReadTo::default(),
    };
    read_from(path, seen)
}

/// Where a follow with `tail` starts a file: the first line start in its
/// last `tail` bytes, or else the start of the line they lie in.
pub fn tail_start(path: &Path, tail: u64) -> std::io::Result<u64> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let from = size.saturating_sub(tail);
    if from == 0 {
        return Ok(0);
    }
    // A line starts after a newline, and the file's end starts none.
    if let Some(newline) = first_newline(&mut file, from - 1, size - 1)? {
        return Ok(newline + 1);
    }
    Ok(last_newline(&mut file, from)?.map_or(0, |newline| newline + 1))
}

/// Where the line that `path`'s byte `end` falls in starts: `end` itself
/// when a newline ends what is before it.
pub fn line_start(path: &Path, end: u64) -> std::io::Result<u64> {
    let mut file = File::open(path)?;
    Ok(last_newline(&mut file, end)?.map_or(0, |newline| newline + 1))
}

/// Where the first newline in `start..end` is.
fn first_newline(file: &mut File, start: u64, end: u64) -> std::io::Result<Option<u64>> {
    let mut block = Vec::new();
    let mut at = start;
    while at < end {
        read_block(file, at, (end - at).min(BLOCK), &mut block)?;
        if let Some(index) = block.iter().position(|&byte| byte == b'\n') {
            return Ok(Some(at + index as u64));
        }
        if block.is_empty() {
            break;
        }
        at += block.len() as u64;
    }
    Ok(None)
}

/// Where the last newline before `end` is.
fn last_newline(file: &mut File, end: u64) -> std::io::Result<Option<u64>> {
    let mut block = Vec::new();
    let mut end = end;
    while end > 0 {
        let start = end.saturating_sub(BLOCK);
        read_block(file, start, end - start, &mut block)?;
        if let Some(index) = block.iter().rposition(|&byte| byte == b'\n') {
            return Ok(Some(start + index as u64));
        }
        end = start;
    }
    Ok(None)
}

/// The bytes of `path` in `range`, at most [`CHUNK`] of them, and the
/// file's length.
pub fn read_range(path: &Path, range: Range<u64>) -> std::io::Result<(u64, Vec<u8>)> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let length = (range.end.saturating_sub(range.start)).min(CHUNK as u64);
    let mut bytes = Vec::new();
    read_block(&mut file, range.start, length, &mut bytes)?;
    Ok((size, bytes))
}

/// Up to `length` bytes from `at` into `block`; fewer where the file now
/// ends sooner, as one its tool wrote again.
pub(super) fn read_block(
    file: &mut File,
    at: u64,
    length: u64,
    block: &mut Vec<u8>,
) -> std::io::Result<()> {
    block.clear();
    file.seek(SeekFrom::Start(at))?;
    file.by_ref().take(length).read_to_end(block)?;
    Ok(())
}

#[cfg(test)]
mod tests;
