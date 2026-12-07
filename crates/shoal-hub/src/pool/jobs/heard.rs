//! The hub times a machine heard in the replies to its job reports, which
//! date its next polls by the hub's clock.
use std::collections::VecDeque;

use crate::time::UnixTime;

/// How many replies a machine keeps: enough for every repository whose
/// poll may run while another's reply arrives.
const KEPT: usize = 16;

/// The hub times a machine heard, each with when it heard it by its own
/// clock, oldest first.
#[derive(Debug, Default)]
pub(crate) struct HeardTimes(VecDeque<(UnixTime, UnixTime)>);

impl HeardTimes {
    /// Keep `hub`, the hub's time in a reply this machine heard at `here`.
    pub(crate) fn heard(&mut self, here: UnixTime, hub: UnixTime) {
        if self.0.len() == KEPT {
            self.0.pop_front();
        }
        self.0.push_back((here, hub));
    }

    /// The latest hub time this machine heard before `here`, by its clock.
    /// A reply heard within the same second may have come after, so it
    /// counts as none.
    pub(crate) fn before(&self, here: UnixTime) -> Option<UnixTime> {
        (self.0.iter())
            .filter(|(heard, _)| *heard < here)
            .map(|(_, hub)| *hub)
            .max()
    }
}

#[cfg(test)]
mod tests;
