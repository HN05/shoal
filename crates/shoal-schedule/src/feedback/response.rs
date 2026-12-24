use std::{collections::VecDeque, time::Duration};

/// The responses kept, which bounds what the daemon stores. The slowest of
/// them counts, so a slow one raises the response at once and leaves it only
/// after this many faster ones.
const KEPT: usize = 40;

/// How long the machine takes from Shoal's decision to free memory until a
/// reading shows it, as measured.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Responses(VecDeque<Duration>);

impl Responses {
    pub fn record(&mut self, took: Duration) {
        self.0.push_back(took);
        if self.0.len() > KEPT {
            self.0.pop_front();
        }
    }

    /// None before the first measurement.
    pub fn slowest(&self) -> Option<Duration> {
        self.0.iter().copied().max()
    }
}
