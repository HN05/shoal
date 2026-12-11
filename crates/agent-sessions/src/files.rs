use crate::Framing;

#[derive(Debug)]
pub(crate) struct FileRead {
    framing: Framing,
    position: u64,
    pending: Vec<u8>,
    pending_at: u64,
    /// It lost bytes, so what comes before the next line's start belongs
    /// to a record it cannot read.
    skipping: bool,
    finished: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) at: u64,
    pub(crate) bytes: Vec<u8>,
}

impl FileRead {
    pub(crate) fn new(framing: Framing) -> Self {
        Self {
            framing,
            position: 0,
            pending: Vec::new(),
            pending_at: 0,
            skipping: false,
            finished: false,
        }
    }

    pub(crate) fn started(&self) -> bool {
        self.position > 0
    }

    pub(crate) fn whole_to(&self) -> u64 {
        match self.pending.is_empty() || self.skipping {
            true => self.position,
            false => self.pending_at,
        }
    }

    pub(crate) fn take(&mut self, offset: u64, bytes: &[u8]) -> Vec<Line> {
        let Some((at, bytes)) = self.unread(offset, bytes) else {
            return Vec::new();
        };
        if self.pending.is_empty() {
            self.pending_at = at;
        }
        match self.framing {
            Framing::Lines => self.lines(bytes),
            Framing::Document => self.document(bytes),
            Framing::Ignored => Vec::new(),
        }
    }

    /// Bytes after a gap start mid-record, so it drops the partial record
    /// before them and skips to the next record. A file's
    /// first bytes start a record wherever they start, as a follow from a
    /// file's tail sends them.
    fn unread<'a>(&mut self, offset: u64, bytes: &'a [u8]) -> Option<(u64, &'a [u8])> {
        let end = offset + bytes.len() as u64;
        if end <= self.position {
            return None;
        }
        let unread = match offset.checked_sub(self.position) {
            Some(0) => (offset, bytes),
            Some(_) if !self.started() => (offset, bytes),
            Some(_gap) => {
                self.pending.clear();
                self.skipping = true;
                (offset, bytes)
            }
            None => {
                let skip = usize::try_from(self.position - offset).ok()?;
                (self.position, &bytes[skip..])
            }
        };
        self.position = end;
        Some(unread)
    }

    fn lines(&mut self, bytes: &[u8]) -> Vec<Line> {
        self.pending.extend_from_slice(bytes);
        if self.skipping {
            let Some(end) = self.pending.iter().position(|&byte| byte == b'\n') else {
                self.pending.clear();
                return Vec::new();
            };
            self.pending.drain(..=end);
            self.pending_at += end as u64 + 1;
            self.skipping = false;
        }
        let Some(end) = self.pending.iter().rposition(|&byte| byte == b'\n') else {
            return Vec::new();
        };
        let whole: Vec<u8> = self.pending.drain(..=end).collect();
        let at = self.pending_at;
        self.pending_at += whole.len() as u64;
        split_lines(at, &whole)
    }

    /// A document that lost bytes stays unread until its tool writes it
    /// anew.
    fn document(&mut self, bytes: &[u8]) -> Vec<Line> {
        if self.finished || self.skipping {
            return Vec::new();
        }
        self.pending.extend_from_slice(bytes);
        if serde_json::from_slice::<serde::de::IgnoredAny>(&self.pending).is_err() {
            return Vec::new();
        }
        self.finished = true;
        let bytes = std::mem::take(&mut self.pending);
        let at = self.pending_at;
        self.pending_at += bytes.len() as u64;
        vec![Line { at, bytes }]
    }
}

pub(crate) fn split_lines(at: u64, whole: &[u8]) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut start = 0;
    for line in whole.split_inclusive(|&byte| byte == b'\n') {
        if !line.trim_ascii().is_empty() {
            lines.push(Line {
                at: at + start as u64,
                bytes: line.to_vec(),
            });
        }
        start += line.len();
    }
    lines
}

#[cfg(test)]
mod tests;
