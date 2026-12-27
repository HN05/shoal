use shoal_forge::test_support::snapshots::{
    described_update, snapshots, state, update_values, watch_records,
};
use shoal_ids::space_ids::SpaceId;

use super::{StoredCursor, StoredObserved, StoredPending};

fn work() -> SpaceId {
    SpaceId::from("work")
}

fn pull(at: usize) -> String {
    format!("https://forge.example/team/repo/pulls/{at}")
}

pub(super) fn cursors() -> Vec<StoredCursor> {
    (watch_records().into_iter().enumerate())
        .map(|(at, record)| StoredCursor {
            space_id: work(),
            url: pull(at),
            state: state(at),
            record,
        })
        .collect()
}

pub(super) fn observed() -> Vec<StoredObserved> {
    (snapshots().into_iter().enumerate())
        .map(|(at, snapshot)| StoredObserved {
            space_id: work(),
            url: pull(at),
            state: state(at),
            snapshot,
        })
        .collect()
}

pub(super) fn pending() -> Vec<StoredPending> {
    let pending = |at: usize, updates: Vec<serde_json::Value>| StoredPending {
        space_id: work(),
        url: pull(at),
        updates: serde_json::from_value(serde_json::Value::Array(updates)).unwrap(),
    };
    vec![
        pending(0, update_values()),
        pending(1, vec![described_update()]),
    ]
}
