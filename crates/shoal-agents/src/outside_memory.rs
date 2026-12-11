use std::{collections::VecDeque, time::Duration};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::run_usage::{COVERED, overrun_bound};
use shoal_store::{Key, State, Write};

use crate::time::UnixTime;

/// How far ahead each origin measures growth: a build's typical length.
const HORIZON: Duration = Duration::from_secs(15 * 60);

/// How long after one origin the next starts.
const EVERY: Duration = Duration::from_secs(5 * 60);

/// How many origins at most see one rise of memory outside Shoal that
/// lasts no longer than a build's typical length: those that start in
/// the horizon before its end, and those while it lasts.
const SEEING_ONE_RISE: u64 = 2 * HORIZON.as_secs() / EVERY.as_secs();

/// How long an origin counts toward the margin: a day, so that the hours
/// the user works count however long ago they were.
const KEPT: Duration = Duration::from_secs(24 * 60 * 60);

shoal_store::stored_record! {
    /// One origin: what memory outside Shoal's work read, and the most it
    /// read over the horizon after.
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

/// A reading of memory outside Shoal's work, and the most a reading
/// reached in the horizon after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Origin {
    pub at: UnixTime,
    pub outside: u64,
    pub highest: u64,
}

impl Origin {
    /// When its horizon passed, and the most it read became known.
    pub(crate) fn ended_at(&self) -> UnixTime {
        self.at + HORIZON
    }

    /// How far memory outside Shoal grew past its reading at the origin.
    fn growth(&self) -> u64 {
        self.highest.saturating_sub(self.outside)
    }
}

/// The origins whose horizon has yet to pass, and when the latest reading
/// came.
#[derive(Debug, Default)]
pub(crate) struct Series {
    open: VecDeque<Origin>,
    last: Option<UnixTime>,
}

impl Series {
    /// Follow `outside`, read at `at`, and return the origins whose horizon
    /// it ended. A missing reading, or one more than `gap` after the
    /// previous, drops the open origins: how far memory grew across the
    /// gap is unknown.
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
        if (self.open.back()).is_none_or(|latest| at.duration_since(latest.at) >= EVERY) {
            self.open.push_back(Origin {
                at,
                outside,
                highest: outside,
            });
        }
        ended
    }

    /// Take the open origins whose horizon has passed at `at`.
    fn ended(&mut self, at: UnixTime) -> Vec<Origin> {
        let mut ended = Vec::new();
        while let Some(origin) = self.open.front()
            && at.duration_since(origin.at) >= HORIZON
        {
            ended.extend(self.open.pop_front());
        }
        ended
    }
}

/// The bytes admission keeps free at `now` beyond what memory outside
/// Shoal's work reads, for it to grow: the growth that about nine origins
/// in ten of the last day stayed within. Nothing before enough origins,
/// when it holds what it reads. `docs/design/queue.md` gives the rule.
pub fn margin(state: &State, now: UnixTime) -> u64 {
    kept_margin(state.all::<OriginKind>(), now)
}

/// The margin that those of `origins` that still count at `now` set.
pub(crate) fn kept_margin<'a>(origins: impl Iterator<Item = &'a Origin>, now: UnixTime) -> u64 {
    let kept = origins.filter(|origin| !expired(origin, now));
    margin_of(kept.map(Origin::growth))
}

/// The origins `state` keeps, which a replay reads.
pub(crate) fn origins(state: &State) -> Vec<Origin> {
    state.all::<OriginKind>().copied().collect()
}

/// The margin that the `growths` of the kept origins set.
fn margin_of(growths: impl Iterator<Item = u64>) -> u64 {
    let growths: Vec<f64> = growths.map(|growth| growth as f64).collect();
    if growths.len() < enough_origins() {
        return 0;
    }
    overrun_bound(growths).map_or(0, |bound| bound as u64)
}

/// How many origins the margin needs: enough that those which see one
/// rise stay within the share it leaves uncovered, so a one-off spike,
/// such as a single build outside Shoal, never sets it alone, whether it
/// rises at once or over a build's length.
fn enough_origins() -> usize {
    (SEEING_ONE_RISE as f64 / (1.0 - COVERED)).round() as usize + 1
}

/// Whether `origin` no longer counts at `now`.
fn expired(origin: &Origin, now: UnixTime) -> bool {
    now.duration_since(origin.at) >= KEPT
}

/// Keep the `ended` origins, and forget those that no longer count at
/// `now`.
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
