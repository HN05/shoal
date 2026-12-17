//! The terminal stream starts with a Ghostty snapshot, then carries the program's output with
//! Rex's metadata as `ESC _ rex1;<nonce>;<json> ESC \` sequences. Adapted from Rex Rune's stream
//! handling (MIT), <https://github.com/shuv1337/rex-rune/blob/HEAD/src/wire.rs>.

use std::num::NonZeroU64;

use serde::Deserialize;

use crate::{ClientId, Error, Result};

const SNAPSHOT_ENVELOPE: &[u8] = b"GHOSTSNP\x01\x00";
const RECORD_HEADER_BYTES: usize = 10;
const FINISH_RECORD: u16 = 6;
const SNAPSHOT_LIMIT_BYTES: usize = 256 * 1024 * 1024;
// Ghostty's own parser drops a longer APC.
const METADATA_LIMIT_BYTES: usize = 1024 * 1024;
const TERMINATOR: &[u8] = b"\x1b\\";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    /// The terminal's state in Ghostty's snapshot format, for a Ghostty-based emulator to restore.
    Snapshot(Vec<u8>),
    Output(Vec<u8>),
    Metadata(Metadata),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Metadata {
    Resize(Resize),
    Theme(Theme),
    ChildExited { exit_code: Option<i64> },
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Resize {
    #[serde(rename = "cols")]
    pub columns: u16,
    pub rows: u16,
    #[serde(default)]
    pub cell_width_px: u32,
    #[serde(default)]
    pub cell_height_px: u32,
    /// The block's owner when the size was set.
    #[serde(default)]
    pub owner: Option<ClientId>,
}

/// The terminal's default colors. Each replaces the one before it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Theme {
    #[serde(default)]
    pub foreground: Option<String>,
    #[serde(default)]
    pub background: Option<String>,
    #[serde(default)]
    pub cursor: Option<String>,
    /// Changes to the 256-color palette, each as `index=RRGGBB`.
    #[serde(default)]
    pub palette: Option<Vec<String>>,
    #[serde(default)]
    pub scheme: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum WireMetadata {
    Resize(Resize),
    Theme(Theme),
    ChildExited {
        #[serde(default)]
        exit_code: Option<i64>,
    },
    #[serde(other)]
    Unknown,
}

/// Turns stream bytes, split or joined at any boundary, into pieces.
pub(crate) struct Decoder {
    metadata_prefix: Vec<u8>,
    phase: Phase,
    received: u64,
}

enum Phase {
    Snapshot(SnapshotScan),
    Live { pending: Vec<u8> },
}

#[derive(Default)]
struct SnapshotScan {
    bytes: Vec<u8>,
    next_record: Option<usize>,
}

impl Decoder {
    pub(crate) fn new(nonce: NonZeroU64) -> Self {
        Self {
            metadata_prefix: format!("\x1b_rex1;{nonce};").into_bytes(),
            phase: Phase::Snapshot(SnapshotScan::default()),
            received: 0,
        }
    }

    /// The stream bytes fed so far, which a RESUME reports.
    pub(crate) fn received(&self) -> u64 {
        self.received
    }

    pub(crate) fn feed(&mut self, bytes: &[u8], pieces: &mut Vec<Piece>) -> Result<()> {
        self.received += bytes.len() as u64;
        match &mut self.phase {
            Phase::Snapshot(scan) => {
                let Some((snapshot, rest)) = scan.push(bytes)? else {
                    return Ok(());
                };
                pieces.push(Piece::Snapshot(snapshot));
                let mut pending = Vec::new();
                scan_live(&self.metadata_prefix, &mut pending, &rest, pieces)?;
                self.phase = Phase::Live { pending };
                Ok(())
            }
            Phase::Live { pending } => scan_live(&self.metadata_prefix, pending, bytes, pieces),
        }
    }
}

impl SnapshotScan {
    /// Returns the snapshot and the bytes after it once its FINISH record has arrived.
    fn push(&mut self, bytes: &[u8]) -> Result<Option<(Vec<u8>, Vec<u8>)>> {
        if self.bytes.len() + bytes.len() > SNAPSHOT_LIMIT_BYTES {
            return Err(Error::protocol("the terminal snapshot exceeds 256 MiB"));
        }
        self.bytes.extend_from_slice(bytes);
        let mut next = match self.next_record {
            Some(next) => next,
            None if self.bytes.len() < SNAPSHOT_ENVELOPE.len() => return Ok(None),
            None if self.bytes.starts_with(SNAPSHOT_ENVELOPE) => SNAPSHOT_ENVELOPE.len(),
            None => return Err(Error::protocol("unsupported terminal snapshot format")),
        };
        while let Some(header) = self.bytes.get(next..next + RECORD_HEADER_BYTES) {
            let tag = u16::from_le_bytes([header[0], header[1]]);
            let length = u32::from_le_bytes(header[2..6].try_into().expect("4 bytes")) as usize;
            let end = next + RECORD_HEADER_BYTES + length;
            if end > SNAPSHOT_LIMIT_BYTES {
                return Err(Error::protocol("the terminal snapshot exceeds 256 MiB"));
            }
            if end > self.bytes.len() {
                break;
            }
            next = end;
            if tag == FINISH_RECORD {
                let rest = self.bytes.split_off(end);
                return Ok(Some((std::mem::take(&mut self.bytes), rest)));
            }
        }
        self.next_record = Some(next);
        Ok(None)
    }
}

/// Splits output from this channel's metadata. `pending` holds an escape sequence that may
/// still become metadata once more bytes arrive.
fn scan_live(
    prefix: &[u8],
    pending: &mut Vec<u8>,
    bytes: &[u8],
    pieces: &mut Vec<Piece>,
) -> Result<()> {
    let mut buffer = std::mem::take(pending);
    buffer.extend_from_slice(bytes);
    let mut output = Vec::new();
    let mut output_from = 0;
    let mut search_from = 0;
    while let Some(offset) = buffer[search_from..].iter().position(|&byte| byte == 0x1b) {
        let at = search_from + offset;
        let tail = &buffer[at..];
        if tail.len() < prefix.len() && !prefix.starts_with(tail)
            || tail.len() >= prefix.len() && !tail.starts_with(prefix)
        {
            search_from = at + 1;
            continue;
        }
        output.extend_from_slice(&buffer[output_from..at]);
        let body = at + prefix.len();
        let terminator = buffer
            .get(body..)
            .and_then(|rest| rest.windows(TERMINATOR.len()).position(|w| w == TERMINATOR));
        let Some(length) = terminator else {
            if tail.len() > METADATA_LIMIT_BYTES {
                return Err(Error::protocol("Rex stream metadata exceeds 1 MiB"));
            }
            *pending = tail.to_vec();
            push_output(pieces, output);
            return Ok(());
        };
        let end = body + length + TERMINATOR.len();
        if end - at > METADATA_LIMIT_BYTES {
            return Err(Error::protocol("Rex stream metadata exceeds 1 MiB"));
        }
        push_output(pieces, std::mem::take(&mut output));
        if let Some(metadata) = metadata(&buffer[body..body + length])? {
            pieces.push(Piece::Metadata(metadata));
        }
        output_from = end;
        search_from = end;
    }
    output.extend_from_slice(&buffer[output_from..]);
    push_output(pieces, output);
    Ok(())
}

fn push_output(pieces: &mut Vec<Piece>, output: Vec<u8>) {
    if output.is_empty() {
        return;
    }
    if let Some(Piece::Output(previous)) = pieces.last_mut() {
        previous.extend(output);
    } else {
        pieces.push(Piece::Output(output));
    }
}

fn metadata(json: &[u8]) -> Result<Option<Metadata>> {
    let wire = serde_json::from_slice(json)
        .map_err(|error| Error::protocol(format!("invalid stream metadata: {error}")))?;
    Ok(match wire {
        WireMetadata::Resize(resize) => Some(Metadata::Resize(resize)),
        WireMetadata::Theme(theme) => Some(Metadata::Theme(theme)),
        WireMetadata::ChildExited { exit_code } => Some(Metadata::ChildExited { exit_code }),
        WireMetadata::Unknown => None,
    })
}
