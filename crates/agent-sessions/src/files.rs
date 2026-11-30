//! Cutting a session file's bytes into its records as they arrive, keeping
//! a partial record until the rest of it comes.
use serde_json::Value;

use crate::Framing;

/// What the session read of one file.
#[derive(Debug)]
pub(crate) struct FileRead {
    framing: Framing,
    /// Where the bytes it was given end.
    position: u64,
    /// Bytes of a record that is not whole yet.
    pending: Vec<u8>,
    /// It lost bytes, so what comes before the next line's start belongs
    /// to a record it cannot read.
    skipping: bool,
    /// Its document was read.
    finished: bool,
}

/// A record of a file, or a line that holds none.
#[derive(Debug, PartialEq)]
pub(crate) enum Piece {
    Record(Value),
    Unreadable(String),
}

impl FileRead {
    pub(crate) fn new(framing: Framing) -> Self {
        Self {
            framing,
            position: 0,
            pending: Vec::new(),
            skipping: false,
            finished: false,
        }
    }

    /// Whether it was given any of the file's bytes.
    pub(crate) fn started(&self) -> bool {
        self.position > 0
    }

    /// The records that `bytes`, the file's from `offset`, complete.
    pub(crate) fn take(&mut self, offset: u64, bytes: &[u8]) -> Vec<Piece> {
        let Some(bytes) = self.unread(offset, bytes) else {
            return Vec::new();
        };
        match self.framing {
            Framing::Lines => self.lines(bytes),
            Framing::Document => self.document(bytes),
            Framing::Ignored => Vec::new(),
        }
    }

    /// What of `bytes`, from `offset`, it was not given before. Bytes after
    /// a gap start mid-record, so it drops the partial record before them
    /// and skips to the next record. A file's first bytes start a record
    /// wherever they start, as a follow from a file's tail sends them.
    fn unread<'a>(&mut self, offset: u64, bytes: &'a [u8]) -> Option<&'a [u8]> {
        let end = offset + bytes.len() as u64;
        if end <= self.position {
            return None;
        }
        let bytes = match offset.checked_sub(self.position) {
            Some(0) => bytes,
            Some(_) if !self.started() => bytes,
            Some(_gap) => {
                self.pending.clear();
                self.skipping = true;
                bytes
            }
            None => &bytes[usize::try_from(self.position - offset).ok()?..],
        };
        self.position = end;
        Some(bytes)
    }

    /// The lines that `bytes` complete, each a record.
    fn lines(&mut self, bytes: &[u8]) -> Vec<Piece> {
        self.pending.extend_from_slice(bytes);
        if self.skipping {
            let Some(end) = self.pending.iter().position(|&byte| byte == b'\n') else {
                self.pending.clear();
                return Vec::new();
            };
            self.pending.drain(..=end);
            self.skipping = false;
        }
        let Some(end) = self.pending.iter().rposition(|&byte| byte == b'\n') else {
            return Vec::new();
        };
        let whole: Vec<u8> = self.pending.drain(..=end).collect();
        whole
            .split(|&byte| byte == b'\n')
            .filter(|line| !line.trim_ascii().is_empty())
            .map(piece)
            .collect()
    }

    /// The document, once `bytes` complete it. A document that lost bytes
    /// stays unread until its tool writes it anew.
    fn document(&mut self, bytes: &[u8]) -> Vec<Piece> {
        if self.finished || self.skipping {
            return Vec::new();
        }
        self.pending.extend_from_slice(bytes);
        let Ok(record) = serde_json::from_slice(&self.pending) else {
            return Vec::new();
        };
        self.finished = true;
        self.pending = Vec::new();
        vec![Piece::Record(record)]
    }
}

fn piece(line: &[u8]) -> Piece {
    match serde_json::from_slice(line) {
        Ok(record) => Piece::Record(record),
        Err(_) => Piece::Unreadable(String::from_utf8_lossy(line.trim_ascii()).into_owned()),
    }
}

#[cfg(test)]
mod tests;
