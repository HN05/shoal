//! Reading a session's files: from where a follow read to, as the tool
//! wrote them, unread.
use std::{
    io::{Read as _, Seek as _, SeekFrom},
    path::Path,
};

use shoal_protocol::{protocol::MAX_FRAME, transcripts::ReadTo};

/// What fits in a frame in base64, with room for the rest of the frame and
/// the file's path.
pub const CHUNK: usize = (MAX_FRAME - (8 << 10)) / 4 * 3;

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

#[cfg(test)]
mod tests;
