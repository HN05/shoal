use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_store::{Key, State, Write};

use crate::time::UnixTime;

const RETENTION: Duration = Duration::from_secs(15 * 60);

shoal_store::stored_record! {
    /// Outlives the queue entry and the workspace, until it expires.
    pub(crate) StartedKind(StoredStart) kind started_launches {
        fn key(start: &StoredStart) -> Key {
            Key::new(start.entry_id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = StartedWriter;
    samples = vec![StoredStart {
        entry_id: "entry-0".into(),
        workspace: "work".into(),
        started_at: UnixTime::from_seconds(1_795_721_037),
    }];
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredStart {
    entry_id: QueueEntryId,
    workspace: SpaceId,
    started_at: UnixTime,
}

impl StoredStart {
    fn kept(&self, now: UnixTime) -> bool {
        self.started_at > now - RETENTION
    }
}

pub(super) fn record(tx: &Write<'_>, entry: &QueueEntryId, workspace: &SpaceId, now: UnixTime) {
    let writer = StartedWriter::new();
    let state = tx.state();
    let expired = state.all::<StartedKind>().filter(|start| !start.kept(now));
    for expired in expired {
        tx.remove(&writer, &Key::new(expired.entry_id.as_str()));
    }
    let start = StoredStart {
        entry_id: entry.clone(),
        workspace: workspace.clone(),
        started_at: now,
    };
    tx.put(&writer, start);
}

pub(super) fn workspace(state: &State, entry: &QueueEntryId, now: UnixTime) -> Option<SpaceId> {
    let start = state.get::<StartedKind>(&Key::new(entry.as_str()))?;
    start.kept(now).then(|| start.workspace.clone())
}

#[cfg(test)]
mod tests;
