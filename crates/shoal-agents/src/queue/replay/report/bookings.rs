use std::{collections::BTreeMap, fmt::Write as _, time::Duration};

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

/// How far work started past the first time a pass booked it for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Slips {
    /// The seconds past it, none past it for work that started by then.
    pub by: Stats,
    /// The work that started more than [`LATE`] past it.
    pub late: usize,
}

/// How far past its booking work may start and still count as on time.
const LATE: Duration = Duration::from_secs(60);

impl Slips {
    /// The slips of `seconds`, none without booked work that started.
    pub(super) fn of(seconds: Vec<u64>) -> Option<Self> {
        let late = seconds.iter().filter(|by| **by > LATE.as_secs()).count();
        (!seconds.is_empty()).then(|| Self {
            by: Stats::of(seconds),
            late,
        })
    }
}

/// The builds that could have started in the memory that later peers which
/// started first held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct HeldUp {
    /// The seconds each was held up.
    pub seconds: Stats,
    /// The later peers that did.
    pub by: usize,
}

impl HeldUp {
    /// Each build with how many later peers held it up, and for how long.
    pub(super) fn of(builds: impl Iterator<Item = (usize, Duration)>) -> Option<Self> {
        let (by, seconds): (Vec<usize>, Vec<u64>) =
            builds.map(|(by, time)| (by, time.as_secs())).unzip();
        (!seconds.is_empty()).then(|| Self {
            seconds: Stats::of(seconds),
            by: by.iter().sum(),
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Bookings {
    pub booked: Option<Stats>,
    pub slips: Option<Slips>,
    /// How many later arrivals of its priority and tier started before each
    /// build that started.
    pub overtaken: Option<Stats>,
    pub held_up: Option<HeldUp>,
    pub behind: BTreeMap<Behind, HeldBehind>,
}

impl Bookings {
    pub fn render(&self) -> String {
        let mut text = String::new();
        if let Some(booked) = &self.booked {
            let _ = writeln!(text, "Booked work's wait  {STATS_HEADER}");
            let _ = writeln!(text, "  {:<17} {}", "booked", booked.render());
        }
        if let Some(slips) = &self.slips {
            let _ = writeln!(text, "  {:<17} {}", "started late by", slips.by.render());
            let _ = writeln!(text, "  {:<17} {:>7}", "over a minute", slips.late);
        }
        if let Some(Stats {
            count,
            p50,
            p90,
            max,
        }) = &self.overtaken
        {
            let _ = writeln!(text, "Later peers started first");
            let _ = writeln!(
                text,
                "  {:<17} {count:>7} {p50:>7} {p90:>7} {max:>7}",
                "builds"
            );
        }
        if let Some(held_up) = &self.held_up {
            let _ = writeln!(
                text,
                "  {:<17} {}",
                "held up by them",
                held_up.seconds.render()
            );
            let _ = writeln!(text, "  {:<17} {:>7}", "peers that did", held_up.by);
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
