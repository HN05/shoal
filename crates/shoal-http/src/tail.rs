use std::collections::VecDeque;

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

    pub fn into_parts(self) -> (Vec<u8>, u64) {
        (self.kept.into(), self.omitted)
    }
}

#[cfg(test)]
mod tests;
