//! The launches a trigger's firings queued, which the trigger finds by the
//! firing after a restart, as `docs/design/runner.md` (A firing's launch
//! is found again) says.
use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{firing_ids::FiringId, space_ids::SpaceId};
use shoal_store::{Key, State, Write};

use crate::time::UnixTime;

/// How long a firing's launch stays recorded after it was queued, which
/// bounds how long a restart may come after the firing.
const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);

shoal_store::stored_record! {
    /// The space a trigger firing's launch was queued to start its agent
    /// in. It outlives the queue entry, whether it started, failed or was
    /// cancelled, and the space, until it expires.
    pub(crate) FiringKind(StoredFiring) kind firing_launches {
        fn key(launch: &StoredFiring) -> Key {
            Key::new(launch.firing.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = FiringWriter;
    samples = vec![StoredFiring {
        firing: "nightly-firing".into(),
        space: "work".into(),
        queued_at: UnixTime::from_seconds(1_795_721_037),
    }];
}

/// A firing's queued launch.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredFiring {
    firing: FiringId,
    space: SpaceId,
    queued_at: UnixTime,
}

impl StoredFiring {
    /// Whether it is still kept at `now`.
    fn kept(&self, now: UnixTime) -> bool {
        self.queued_at > now - KEPT
    }
}

/// Record that the launch from `firing` was queued at `now` to start its
/// agent in `space`, in the transaction that queues it, forgetting the
/// launches queued long ago.
pub(super) fn record(tx: &Write<'_>, firing: &FiringId, space: &SpaceId, now: UnixTime) {
    let writer = FiringWriter::new();
    let state = tx.state();
    for expired in state.all::<FiringKind>().filter(|launch| !launch.kept(now)) {
        tx.remove(&writer, &Key::new(expired.firing.as_str()));
    }
    let launch = StoredFiring {
        firing: firing.clone(),
        space: space.clone(),
        queued_at: now,
    };
    tx.put(&writer, launch);
}

/// The space the launch from `firing` was queued to start its agent in,
/// while it is kept at `now`.
pub(super) fn space(state: &State, firing: &FiringId, now: UnixTime) -> Option<SpaceId> {
    let launch = state.get::<FiringKind>(&Key::new(firing.as_str()))?;
    launch.kept(now).then(|| launch.space.clone())
}

#[cfg(test)]
mod tests;
