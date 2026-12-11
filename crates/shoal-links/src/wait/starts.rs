//! When polls of item activity began, and the latest reads each watch's
//! cursor took.
use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Space;
use shoal_protocol::time::UnixTime;

use crate::Links;

/// When a poll of item activity began: its time, which the space's own
/// changes are compared with, and its place among the daemon's reads,
/// which tells it from another read made in the same second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PollStart {
    pub at: UnixTime,
    pub(crate) read: u64,
}

/// A read a watch's cursor took: one of the daemon's own, by its start, or
/// one a poll took from another read, by when that read began.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorRead {
    Own(PollStart),
    Taken(UnixTime),
}

/// The latest reads a cursor took of each kind. A taken read tells only
/// the second it began in, so it orders against the daemon's own reads by
/// time.
#[derive(Clone, Copy, Default)]
struct Latest {
    own: Option<PollStart>,
    taken: Option<UnixTime>,
    /// Where the daemon's reads stood when the cursor last took one.
    noted: ReadMark,
}

/// A point in the daemon's sequence of reads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReadMark(u64);

impl Latest {
    fn took(&mut self, read: CursorRead) {
        match read {
            CursorRead::Own(start) => {
                if self.own.is_none_or(|own| start.read > own.read) {
                    self.own = Some(start);
                }
            }
            CursorRead::Taken(began) => self.taken = self.taken.max(Some(began)),
        }
    }

    /// Whether the cursor took a read that began after `read`, which may
    /// then show the item as it was before. A read that began in the same
    /// second as a read compared by time counts as later.
    fn after(&self, read: CursorRead) -> bool {
        match read {
            CursorRead::Own(poll) => {
                self.own.is_some_and(|own| own.read > poll.read)
                    || self.taken.is_some_and(|taken| taken >= poll.at)
            }
            CursorRead::Taken(began) => {
                self.own.is_some_and(|own| own.at >= began)
                    || self.taken.is_some_and(|taken| taken >= began)
            }
        }
    }
}

/// The daemon's reads of items for watches, numbered in the order they
/// began, and the latest reads each watch's cursor took, from its start or
/// a poll. A read in flight ends with the daemon, so none of this outlives
/// it.
#[derive(Default)]
pub struct WatchStarts {
    reads: AtomicU64,
    latest: Mutex<HashMap<(SpaceId, String), Latest>>,
}

impl WatchStarts {
    /// The number of a read beginning now.
    fn begin(&self) -> u64 {
        self.reads.fetch_add(1, Ordering::SeqCst)
    }

    /// A mark that every read noted before it is below, and every read
    /// noted after it is at or above.
    pub fn mark(&self) -> ReadMark {
        ReadMark(self.reads.fetch_add(1, Ordering::SeqCst) + 1)
    }

    fn current(&self) -> ReadMark {
        ReadMark(self.reads.load(Ordering::SeqCst))
    }

    /// Note that the cursors of the space `id` took each read of an item
    /// in `reads`, as a watch's start or a poll.
    pub fn took<'a>(&self, id: &SpaceId, reads: impl Iterator<Item = (&'a String, CursorRead)>) {
        let mut latest = self.lock();
        let noted = self.current();
        for (url, read) in reads {
            let entry = latest.entry((id.to_owned(), url.clone())).or_default();
            entry.took(read);
            entry.noted = noted;
        }
    }

    /// Which of `urls` the cursors of the space `id` took a read of that
    /// began after the poll that began at `poll`, so the poll may show them
    /// before it. An item in `taken`, which the poll took from another
    /// read, compares when that read began instead.
    pub fn stale<'a>(
        &self,
        id: &SpaceId,
        urls: impl Iterator<Item = &'a String>,
        poll: PollStart,
        taken: &HashMap<String, UnixTime>,
    ) -> Vec<String> {
        let latest = self.lock();
        urls.filter(|url| {
            let read = match taken.get(*url) {
                Some(began) => CursorRead::Taken(*began),
                None => CursorRead::Own(poll),
            };
            let key = (id.to_owned(), (*url).clone());
            latest.get(&key).is_some_and(|latest| latest.after(read))
        })
        .cloned()
        .collect()
    }

    /// Forget the reads of the spaces other than `spaces`, which were
    /// present at `listed`, except those noted since: a space created after
    /// the list may have taken a read already.
    pub fn keep_spaces(&self, spaces: &[Space], listed: ReadMark) {
        let present = |id: &SpaceId| spaces.iter().any(|space| space.id == *id);
        (self.lock()).retain(|(id, _), latest| present(id) || latest.noted >= listed);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(SpaceId, String), Latest>> {
        (self.latest.lock()).unwrap_or_else(|error| error.into_inner())
    }
}

impl Links {
    /// The start of a poll of item activity beginning now.
    pub fn poll_start(&self) -> PollStart {
        self.poll_start_at(UnixTime::now())
    }

    /// The start of a poll beginning now as if at `at`.
    pub fn poll_start_at(&self, at: UnixTime) -> PollStart {
        PollStart {
            at,
            read: self.watch_starts.begin(),
        }
    }

    /// The daemon's reads of items for watches, and the latest reads each
    /// watch's cursor took.
    pub fn watch_starts(&self) -> &WatchStarts {
        &self.watch_starts
    }
}

#[cfg(test)]
mod tests;
