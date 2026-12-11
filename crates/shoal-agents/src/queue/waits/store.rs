//! The recorded waits of the entries admission started, kept as long as
//! the records of runs keep every run.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::{placement::snapshot::DEMAND_WINDOW, time::UnixTime};
use shoal_store::{Key, State, Write, kind_ids};

use super::{QueueWait, Started};

shoal_store::stored_record! {
    /// What an entry waited for until admission started it, with when.
    pub(crate) RecordedWaitKind(StoredWait) kind queue_waits {
        fn key(stored: &StoredWait) -> Key {
            wait_key(stored.number)
        }
    }
    schema = crate::SCHEMA;
    writer = WaitWriter;
    samples = tests::samples();
}

/// A wait admission recorded when it started its entry, numbered in the
/// order the waits were recorded.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredWait {
    number: i64,
    started_at: UnixTime,
    #[serde(flatten)]
    wait: QueueWait,
}

fn wait_key(number: i64) -> Key {
    Key::new(format!("{number:020}"))
}

/// Record that admission started the entries of `waits` at `at`, and
/// forget the waits of entries started before the window the
/// records of runs keep every run of.
pub fn record_waits(tx: &Write<'_>, at: UnixTime, waits: impl IntoIterator<Item = QueueWait>) {
    let writer = WaitWriter::new();
    for wait in waits {
        let number = kind_ids::next(tx, &writer);
        tx.put(
            &writer,
            StoredWait {
                number,
                started_at: at,
                wait,
            },
        );
    }
    let state = tx.state();
    let expired =
        (state.all::<RecordedWaitKind>()).filter(|stored| stored.started_at < at - DEMAND_WINDOW);
    for stored in expired {
        tx.remove(&writer, &wait_key(stored.number));
    }
}

/// The waits of the entries started since `since`, the earliest first.
pub fn waits_since(state: &State, since: UnixTime) -> Vec<Started> {
    let mut started: Vec<&StoredWait> = (state.all::<RecordedWaitKind>())
        .filter(|stored| stored.started_at >= since)
        .collect();
    started.sort_by_key(|stored| (stored.started_at, stored.number));
    (started.into_iter())
        .map(|stored| Started {
            at: stored.started_at,
            wait: stored.wait.clone(),
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests;
