use std::{collections::HashMap, sync::Arc};

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

use super::{
    sharing::{Observed, Record},
    starts::{CursorRead, PollStart, WatchStarts},
};

/// What the daemon keeps in memory of the reads each space's watch cursors
/// took: their place among its reads, and when it recorded them. A poll or
/// a watch's start checks and notes them inside the write that records its
/// observations, so they change with the cursor in one step: a write runs
/// whole once queued, even when the wait that queued it times out.
#[derive(Clone)]
pub(super) struct CursorGuards {
    starts: Arc<WatchStarts>,
    observed: Arc<Observed>,
}

impl CursorGuards {
    pub(super) fn new(starts: Arc<WatchStarts>, observed: Arc<Observed>) -> Self {
        Self { starts, observed }
    }

    /// `observations` without those of items whose cursor of the space `id`
    /// took a read that began after the poll's own, which began at `start`,
    /// or after the read it took an item from, as `taken` gives it.
    pub(super) fn fresh<T>(
        &self,
        id: &SpaceId,
        mut observations: Vec<(String, T)>,
        start: PollStart,
        taken: &HashMap<String, UnixTime>,
    ) -> Vec<(String, T)> {
        let urls = observations.iter().map(|(url, _)| url);
        let mut stale = self.starts.stale(id, urls, start, taken);
        let began = |url: &String| taken[url];
        stale.extend((self.observed).recorded_since(id, Record::Cursor, taken.keys(), began));
        observations.retain(|(url, _)| !stale.contains(url));
        observations
    }

    /// Note that the cursors of the space `id` took `reads` of their items,
    /// recording them at `recorded_at`.
    pub(super) fn took(&self, id: &SpaceId, reads: &[(String, CursorRead)], recorded_at: UnixTime) {
        let urls = reads.iter().map(|(url, _)| url);
        (self.observed).note(id, Record::Cursor, urls, recorded_at);
        (self.starts).took(id, reads.iter().map(|(url, read)| (url, *read)));
    }

    /// Note that the background baselines of the space `id` of `urls`
    /// started from a read recorded at `recorded_at`.
    pub(super) fn baselines_took(&self, id: &SpaceId, urls: &[String], recorded_at: UnixTime) {
        (self.observed).note(id, Record::Baseline, urls.iter(), recorded_at);
    }
}

impl crate::Links {
    pub(super) fn cursor_guards(&self) -> CursorGuards {
        CursorGuards::new(self.watch_starts.clone(), self.observed.clone())
    }
}

#[cfg(test)]
mod tests;
