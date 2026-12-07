//! Where a follow of a session's events read each file to, and what of it a
//! request carries: the files read furthest, as many as fit well within a
//! frame. The daemon sends the others again from their last page, and the
//! cursor passes on only what the follow had not read of them.
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
};

use shoal_protocol::transcripts::events::{EventsRead, SessionEvents};

/// The most a follow spends of its request on where it read each file to,
/// well within a frame.
const RESUME_BYTES: usize = 32 << 10;

#[derive(Debug, Default)]
pub(super) struct Cursor {
    read: BTreeMap<PathBuf, EventsRead>,
    /// The files a follow left out of its request, which the daemon sends
    /// again from their last page, with where it read each to.
    replaying: HashMap<PathBuf, EventsRead>,
}

impl Cursor {
    /// A cursor that read each file to where `from` says.
    pub(super) fn holding(from: BTreeMap<PathBuf, EventsRead>) -> Self {
        Self {
            read: from,
            replaying: HashMap::new(),
        }
    }

    /// Where a follow reads on from: the files read furthest, as many as
    /// [`RESUME_BYTES`] holds. [`Self::take`] passes on only what the
    /// follow had not read of the others.
    pub(super) fn resume(&mut self) -> BTreeMap<PathBuf, EventsRead> {
        let mut read: Vec<_> = self.read.iter().collect();
        read.sort_by_key(|(_, read)| std::cmp::Reverse(read.to));
        let mut from = BTreeMap::new();
        let mut spent = 0;
        self.replaying.clear();
        for (file, read) in read {
            // The entry as JSON, with what separates it from the next.
            let cost = serde_json::to_string(&(file, read)).map_or(usize::MAX, |entry| entry.len());
            if spent + cost <= RESUME_BYTES {
                spent += cost;
                from.insert(file.clone(), read.clone());
            } else {
                self.replaying.insert(file.clone(), read.clone());
            }
        }
        from
    }

    /// What of `events` the follow has not read, keeping where it read
    /// their file to; none once it read them all before. A file that comes
    /// again as another file, as a reset, or ending before where the follow
    /// read it to, comes as a reset, since what the follow read of it no
    /// longer holds: the records of a file that only grows never end before
    /// where they ended.
    pub(super) fn take(&mut self, mut events: SessionEvents) -> Option<SessionEvents> {
        if let Some(seen) = self.replaying.get(&events.file) {
            let same_file =
                !events.reset && seen.identity == events.identity && events.to >= seen.to;
            match same_file {
                true if events.to == seen.to => return None,
                true => {
                    let seen = seen.to;
                    events.events.retain(|event| event.offset >= seen);
                    events.from = events.from.max(seen);
                }
                false => events.reset = true,
            }
            self.replaying.remove(&events.file);
        }
        let read = EventsRead {
            identity: events.identity.clone(),
            to: events.to,
        };
        self.read.insert(events.file.clone(), read);
        Some(events)
    }
}

#[cfg(test)]
mod tests;
