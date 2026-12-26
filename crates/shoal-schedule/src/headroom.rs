//! The bytes that work may still take before memory in use harms the machine
//! or passes the limit of Shoal's work.

use std::time::Instant;

/// One side's: the machine's, or Shoal's work's under its limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Room {
    Bytes(u64),
    /// Shoal's work has no limit of its own.
    Unlimited,
    /// Nobody may plan on any.
    Unread,
}

impl Room {
    /// What `available` of `total` bytes leaves before `percent` of them are
    /// in use.
    pub fn below(percent: u8, total: u64, available: u64) -> Self {
        let level = u128::from(total) * u128::from(percent) / 100;
        let level = u64::try_from(level).unwrap_or(u64::MAX);
        Self::Bytes(level.saturating_sub(total.saturating_sub(available)))
    }
}

/// What a reading left. Work started since `at` may not have used its memory
/// by then, so whoever plans on this counts those starts itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Headroom {
    pub at: Instant,
    pub host: Room,
    pub work: Room,
}

impl Headroom {
    /// What both sides leave. None while either is unread, or neither has a
    /// limit.
    pub fn least(&self) -> Option<u64> {
        match (self.host, self.work) {
            (Room::Unread, _) | (_, Room::Unread) => None,
            (Room::Unlimited, Room::Unlimited) => None,
            (Room::Bytes(bytes), Room::Unlimited) | (Room::Unlimited, Room::Bytes(bytes)) => {
                Some(bytes)
            }
            (Room::Bytes(host), Room::Bytes(work)) => Some(host.min(work)),
        }
    }
}

#[cfg(test)]
mod tests;
