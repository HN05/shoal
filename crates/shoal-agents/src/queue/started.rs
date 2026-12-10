//! The workspace each launch that left the queue started its agent in, kept
//! for a while for a client waiting to attach to it.
use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{firing_ids::FiringId, queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_store::{Key, State, Write};

use crate::time::UnixTime;

/// How long the workspace a launch started its agent in stays recorded
/// after the launch left the queue.
const KEPT: Duration = Duration::from_secs(15 * 60);

/// How long the start of a trigger firing's launch stays recorded, so that
/// the trigger finds it after a restart however long the daemon was down.
const KEPT_FOR_FIRING: Duration = Duration::from_secs(30 * 24 * 60 * 60);

shoal_store::stored_record! {
    /// Where and when a launch started its agent. It outlives the queue
    /// entry and the workspace, until it expires.
    pub(crate) StartedKind(StoredStart) kind started_launches {
        fn key(start: &StoredStart) -> Key {
            Key::new(start.entry_id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = StartedWriter;
    samples = vec![
        StoredStart {
            entry_id: "entry-0".into(),
            workspace: "work".into(),
            started_at: UnixTime::from_seconds(1_795_721_037),
            firing: None,
        },
        StoredStart {
            entry_id: "entry-1".into(),
            workspace: "work".into(),
            started_at: UnixTime::from_seconds(1_795_721_037),
            firing: Some("nightly-firing".into()),
        },
    ];
}

/// A started launch's record.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredStart {
    entry_id: QueueEntryId,
    workspace: SpaceId,
    started_at: UnixTime,
    /// The firing a trigger's launch came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    firing: Option<FiringId>,
}

impl StoredStart {
    /// Whether it is still kept at `now`.
    fn kept(&self, now: UnixTime) -> bool {
        let kept = match self.firing {
            Some(_) => KEPT_FOR_FIRING,
            None => KEPT,
        };
        self.started_at > now - kept
    }
}

/// Record that the launch `entry`, from `firing` when a trigger made it,
/// started its agent in `workspace` at `now`, in the transaction that takes
/// it out of the queue, forgetting launches that started long ago.
pub(super) fn record(
    tx: &Write<'_>,
    entry: &QueueEntryId,
    (workspace, firing): (&SpaceId, Option<FiringId>),
    now: UnixTime,
) {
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
        firing,
    };
    tx.put(&writer, start);
}

/// The workspace the launch `entry` started its agent in, while it is kept
/// at `now`.
pub(super) fn workspace(state: &State, entry: &QueueEntryId, now: UnixTime) -> Option<SpaceId> {
    let start = state.get::<StartedKind>(&Key::new(entry.as_str()))?;
    start.kept(now).then(|| start.workspace.clone())
}

/// The workspace the launch from `firing` started its agent in, while it
/// is kept at `now`.
pub(super) fn of_firing(state: &State, firing: &FiringId, now: UnixTime) -> Option<SpaceId> {
    (state.all::<StartedKind>())
        .find(|start| start.kept(now) && start.firing.as_ref() == Some(firing))
        .map(|start| start.workspace.clone())
}

#[cfg(test)]
mod tests;
