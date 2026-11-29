//! A host clear of overload until a test strains it.
use std::path::Path;
use std::sync::atomic::Ordering;

use super::Recorded;
use crate::daemon::Host;

impl Recorded {
    /// Put the host over its overload thresholds, or clear it.
    pub(crate) fn strain(&self, strained: bool) {
        self.strained.store(strained, Ordering::Relaxed);
    }
}

impl Host for Recorded {
    fn clear_of_overload(&self, _: &[&Path]) -> bool {
        !self.strained.load(Ordering::Relaxed)
    }
}
