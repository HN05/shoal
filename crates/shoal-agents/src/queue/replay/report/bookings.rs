//! What bookings did in a replay: how long the booked work waited, and how
//! long the work behind it waited, while free memory had room for it or
//! not, by what the booking said.
use std::{collections::BTreeMap, fmt::Write as _};

use serde::Serialize;
use shoal_protocol::time::UnixTime;

use super::{STATS_HEADER, Stats, duration, name};
use crate::model::HeldBy;

/// What held work back behind a build that waited for memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Behind {
    /// A build behind a booking whose start is unknown.
    Unknown,
    /// A build behind a booking that starts at the pass, as one that waits
    /// only for displaced work to give its memory back.
    Now,
    /// A build behind a booking that starts later.
    Later,
    /// An agent behind a build that waits for memory.
    Build,
}

impl Behind {
    /// What `held` says held the entry, at a pass at `now`, none for a hold
    /// that no booked build makes.
    pub fn of(held: &HeldBy, now: UnixTime) -> Option<Self> {
        match held {
            HeldBy::BehindBooking { booked: None, .. } => Some(Self::Unknown),
            HeldBy::BehindBooking {
                booked: Some(at), ..
            } => Some(if *at <= now { Self::Now } else { Self::Later }),
            HeldBy::BehindBuild => Some(Self::Build),
            _ => None,
        }
    }
}

/// The seconds work waited behind a booked build.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct HeldBehind {
    pub seconds: u64,
    /// Of them, those while free memory had room for its estimate.
    pub with_room: u64,
}

/// What the bookings of a replay held back, and how long the booked work
/// waited.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Bookings {
    /// The waits of the work a pass booked a start for, that started.
    pub booked: Option<Stats>,
    pub behind: BTreeMap<Behind, HeldBehind>,
}

impl Bookings {
    /// The bookings as lines for people to read.
    pub fn render(&self) -> String {
        let mut text = String::new();
        if let Some(booked) = &self.booked {
            let _ = writeln!(text, "Booked work's wait  {STATS_HEADER}");
            let _ = writeln!(text, "  {:<17} {}", "booked", booked.render());
        }
        if self.behind.is_empty() {
            return text;
        }
        let _ = writeln!(text, "Held behind booking    held w/ room");
        for (behind, held) in &self.behind {
            let _ = writeln!(
                text,
                "  {:<17} {:>7} {:>7}",
                name(behind),
                duration(held.seconds),
                duration(held.with_room)
            );
        }
        text
    }
}

#[cfg(test)]
mod tests;
