use std::{collections::BTreeMap, fmt::Write as _};

use serde::Serialize;
use shoal_protocol::time::UnixTime;

use super::{STATS_HEADER, Stats, duration, name};
use crate::model::HeldBy;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Behind {
    Unknown,
    Now,
    Later,
}

impl Behind {
    pub fn of(held: &HeldBy, now: UnixTime) -> Option<Self> {
        match held {
            HeldBy::BehindBooking { booked: None, .. } => Some(Self::Unknown),
            HeldBy::BehindBooking {
                booked: Some(at), ..
            } => Some(if *at <= now { Self::Now } else { Self::Later }),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct HeldBehind {
    pub seconds: u64,
    pub with_room: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Bookings {
    pub booked: Option<Stats>,
    pub behind: BTreeMap<Behind, HeldBehind>,
}

impl Bookings {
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
