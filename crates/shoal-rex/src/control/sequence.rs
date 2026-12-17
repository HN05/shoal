use serde_json::Value;

use super::events::{self, Decoded, Event};

/// Orders one connection's events, which start at `seq` 1 and never skip a number, against the
/// snapshot a bootstrap returned.
#[derive(Debug, Default)]
pub(crate) struct Sequence {
    last: u64,
    snapshot: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Next {
    Forward(Event),
    /// The snapshot already includes the event.
    Skip,
    /// The client can no longer trust its state and needs a fresh snapshot.
    Refresh(Stale),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Stale {
    Gap { expected: u64, received: u64 },
    Dropped,
    Malformed,
}

impl Sequence {
    /// Records the `seq` of the bootstrap response. Events at or below it are in the snapshot.
    pub(crate) fn snapshot_at(&mut self, seq: u64) {
        self.snapshot = seq;
    }

    pub(crate) fn next(&mut self, seq: u64, payload: Value) -> Next {
        let expected = self.last + 1;
        if seq != expected {
            return Next::Refresh(Stale::Gap {
                expected,
                received: seq,
            });
        }
        self.last = seq;
        if seq <= self.snapshot {
            return Next::Skip;
        }
        match events::decode(payload) {
            Ok(Decoded::Event(event)) => Next::Forward(event),
            Ok(Decoded::Dropped) => Next::Refresh(Stale::Dropped),
            Err(_) => Next::Refresh(Stale::Malformed),
        }
    }
}
