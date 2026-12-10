use std::collections::VecDeque;

/// The last bytes of a body read chunk by chunk, within a bound, with how
/// many bytes before them it left out.
#[derive(Debug)]
pub struct Tail {
    bound: usize,
    kept: VecDeque<u8>,
    omitted: u64,
}

impl Tail {
    pub fn new(bound: usize) -> Self {
        Self {
            bound,
            kept: VecDeque::new(),
            omitted: 0,
        }
    }

    /// Add `chunk` to the end, leaving out what falls beyond the bound.
    pub fn push(&mut self, chunk: &[u8]) {
        let chunk = match chunk.len().checked_sub(self.bound) {
            Some(skipped) => {
                self.leave_out(self.kept.len());
                self.omitted += skipped as u64;
                &chunk[skipped..]
            }
            None => chunk,
        };
        self.kept.extend(chunk);
        self.leave_out(self.kept.len().saturating_sub(self.bound));
    }

    fn leave_out(&mut self, bytes: usize) {
        self.kept.drain(..bytes);
        self.omitted += bytes as u64;
    }

    /// The bytes kept, and how many bytes came before them.
    pub fn into_parts(self) -> (Vec<u8>, u64) {
        (self.kept.into(), self.omitted)
    }
}

#[cfg(test)]
mod tests;
