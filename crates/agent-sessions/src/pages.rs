//! Pages of a session file on a fixed grid, so that every reader asks for
//! the same ones and a page of a file that only grows never changes.
use serde::{Deserialize, Serialize};

/// The bytes of a file each page spans.
pub const PAGE: u64 = 256 << 10;

/// The page of a file that holds the records starting in its span: page
/// `k` spans `k × PAGE` to `(k + 1) × PAGE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Page(pub u64);

/// A page's records, as bytes of its file.
#[derive(Debug, PartialEq, Eq)]
pub struct PageRecords<'a> {
    /// Where the first starts in the file.
    pub at: u64,
    pub bytes: &'a [u8],
}

impl Page {
    /// The page whose span holds `offset`.
    pub fn of(offset: u64) -> Self {
        Self(offset / PAGE)
    }

    /// The page before it, which a reader of its records reads first for
    /// what that page leaves, such as the last usage told; none for page 0.
    pub fn before(self) -> Option<Self> {
        self.0.checked_sub(1).map(Self)
    }

    pub fn start(self) -> u64 {
        self.0 * PAGE
    }

    pub fn end(self) -> u64 {
        self.start() + PAGE
    }

    /// Where reading the page's records starts: the byte before its span,
    /// which tells whether a record starts at the span's start.
    pub fn read_from(self) -> u64 {
        self.start().saturating_sub(1)
    }

    /// The page's records in `bytes`, its file's from `at`, which is at or
    /// before [`Self::read_from`]. None until the bytes reach the end of
    /// its last record. With `to_end`, the bytes reach the file's end, and
    /// the records end where its last whole line does.
    pub fn records(self, at: u64, bytes: &[u8], to_end: bool) -> Option<PageRecords<'_>> {
        let first = match self.start() {
            0 if at == 0 => 0,
            0 => return None,
            start => match next_line(at, bytes, start - 1) {
                Some(first) => first,
                None if to_end => at + bytes.len() as u64,
                None => return None,
            },
        };
        let end = match first < self.end() {
            false => first,
            true => match next_line(at, bytes, self.end() - 1) {
                Some(end) => end,
                None if to_end => last_line_end(at, bytes).max(first),
                None => return None,
            },
        };
        let slice = |offset: u64| usize::try_from(offset - at).ok();
        Some(PageRecords {
            at: first,
            bytes: bytes.get(slice(first)?..slice(end)?)?,
        })
    }
}

/// Where the first line that starts after `from` starts, in `bytes` from
/// `at`; none when they hold no newline from `from` on.
fn next_line(at: u64, bytes: &[u8], from: u64) -> Option<u64> {
    let skip = usize::try_from(from.checked_sub(at)?).ok()?;
    let newline = bytes.get(skip..)?.iter().position(|&byte| byte == b'\n')?;
    Some(at + (skip + newline) as u64 + 1)
}

/// Where the last whole line of `bytes`, from `at`, ends.
fn last_line_end(at: u64, bytes: &[u8]) -> u64 {
    let newline = bytes.iter().rposition(|&byte| byte == b'\n');
    newline.map_or(at, |newline| at + newline as u64 + 1)
}

#[cfg(test)]
mod tests;
