//! Pages of a session file on a fixed grid, so that every reader asks for
//! the same ones and a page of a file that only grows never changes.
use serde::{Deserialize, Serialize};

pub const PAGE: u64 = 256 << 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Page(pub u64);

#[derive(Debug, PartialEq, Eq)]
pub struct PageRecords<'a> {
    pub at: u64,
    pub bytes: &'a [u8],
}

impl Page {
    pub fn of(offset: u64) -> Self {
        Self(offset / PAGE)
    }

    pub fn before(self) -> Option<Self> {
        self.0.checked_sub(1).map(Self)
    }

    pub fn start(self) -> u64 {
        self.0 * PAGE
    }

    pub fn end(self) -> u64 {
        self.start() + PAGE
    }

    pub fn read_from(self) -> u64 {
        self.start().saturating_sub(1)
    }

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

fn next_line(at: u64, bytes: &[u8], from: u64) -> Option<u64> {
    let skip = usize::try_from(from.checked_sub(at)?).ok()?;
    let newline = bytes.get(skip..)?.iter().position(|&byte| byte == b'\n')?;
    Some(at + (skip + newline) as u64 + 1)
}

fn last_line_end(at: u64, bytes: &[u8]) -> u64 {
    let newline = bytes.iter().rposition(|&byte| byte == b'\n');
    newline.map_or(at, |newline| at + newline as u64 + 1)
}

#[cfg(test)]
mod tests;
