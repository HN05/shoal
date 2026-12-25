use std::{collections::VecDeque, time::Duration};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::run_usage::{COVERED, overrun_bound};
use shoal_store::{Key, State, Write};

use crate::time::UnixTime;

const TYPICAL_BUILD: Duration = Duration::from_secs(15 * 60);

const ORIGIN_INTERVAL: Duration = Duration::from_secs(5 * 60);

/// A rise as long as a typical build is seen by the origins that start while it
/// lasts, and by those that started up to that long before it.
const SEEING_ONE_RISE: u64 = 2 * TYPICAL_BUILD.as_secs() / ORIGIN_INTERVAL.as_secs();

/// A day, so that the hours the user works count however long ago they were.
const ORIGIN_RETENTION: Duration = Duration::from_secs(24 * 60 * 60);

shoal_store::stored_record! {
    pub(crate) OriginKind(Origin) kind outside_memory {
        fn key(origin: &Origin) -> Key {
            origin_key(origin)
        }
    }
    schema = crate::SCHEMA;
    writer = OriginWriter;
    samples = vec![Origin {
        at: UnixTime::from_seconds(1_795_721_037),
        outside: 6 << 30,
        highest: 9 << 30,
    }];
}

fn origin_key(origin: &Origin) -> Key {
    Key::new(origin.at.seconds().to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Origin {
    pub at: UnixTime,
    pub outside: u64,
    pub highest: u64,
}

impl Origin {
    pub(crate) fn ended_at(&self) -> UnixTime {
        self.at + TYPICAL_BUILD
    }

    fn growth(&self) -> u64 {
        self.highest.saturating_sub(self.outside)
    }
}

#[derive(Debug, Default)]
pub(crate) struct Series {
    open: VecDeque<Origin>,
    last: Option<UnixTime>,
}

impl Series {
    /// A missing reading, or one more than `gap` after the previous, drops the
    /// open origins: how far memory grew across the gap is unknown.
    pub(crate) fn observe(
        &mut self,
        at: UnixTime,
        outside: Option<u64>,
        gap: Duration,
    ) -> Vec<Origin> {
        let Some(outside) = outside else {
            *self = Self::default();
            return Vec::new();
        };
        if (self.last).is_some_and(|last| at.duration_since(last) > gap) {
            self.open.clear();
        }
        self.last = Some(at);
        for origin in &mut self.open {
            origin.highest = origin.highest.max(outside);
        }
        let ended = self.ended(at);
        if (self.open.back()).is_none_or(|latest| at.duration_since(latest.at) >= ORIGIN_INTERVAL) {
            self.open.push_back(Origin {
                at,
                outside,
                highest: outside,
            });
        }
        ended
    }

    fn ended(&mut self, at: UnixTime) -> Vec<Origin> {
        let mut ended = Vec::new();
        while let Some(origin) = self.open.front()
            && at.duration_since(origin.at) >= TYPICAL_BUILD
        {
            ended.extend(self.open.pop_front());
        }
        ended
    }
}

/// Admission keeps this free for memory outside Shoal's work to grow: about
/// nine origins in ten of the last day stayed within it. Nothing before enough
/// origins.
pub fn margin(state: &State, now: UnixTime) -> u64 {
    kept_margin(state.all::<OriginKind>(), now)
}

pub(crate) fn kept_margin<'a>(origins: impl Iterator<Item = &'a Origin>, now: UnixTime) -> u64 {
    let kept = origins.filter(|origin| !expired(origin, now));
    margin_of(kept.map(Origin::growth))
}

pub(crate) fn origins(state: &State) -> Vec<Origin> {
    state.all::<OriginKind>().copied().collect()
}

fn margin_of(growths: impl Iterator<Item = u64>) -> u64 {
    let growths: Vec<f64> = growths.map(|growth| growth as f64).collect();
    if growths.len() < enough_origins() {
        return 0;
    }
    overrun_bound(growths).map_or(0, |bound| bound as u64)
}

/// Those which see one rise must stay within the share the margin leaves
/// uncovered, so a one-off spike, such as a single build outside Shoal, never
/// sets it alone.
fn enough_origins() -> usize {
    (SEEING_ONE_RISE as f64 / (1.0 - COVERED)).round() as usize + 1
}

fn expired(origin: &Origin, now: UnixTime) -> bool {
    now.duration_since(origin.at) >= ORIGIN_RETENTION
}

pub(crate) fn record(tx: &Write<'_>, ended: &[Origin], now: UnixTime) {
    let writer = OriginWriter::new();
    let expired: Vec<Key> = (tx.state().all::<OriginKind>())
        .filter(|origin| expired(origin, now))
        .map(origin_key)
        .collect();
    for key in &expired {
        tx.remove(&writer, key);
    }
    for origin in ended {
        tx.put(&writer, *origin);
    }
}

#[cfg(test)]
mod tests;
