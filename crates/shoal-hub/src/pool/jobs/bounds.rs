//! The lower bounds that protection's stops of CI jobs set, which the hub
//! keeps for a day for each job's reruns to take.
use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::forge::items::reference::ItemRef;
use shoal_protocol::hub::pool::JobLowerBound;
use shoal_store::{Key, Write};

use super::decide::Bound;
use crate::time::UnixTime;

/// How long the hub keeps a bound: as long as the stopping machine waits
/// for the job's run to allow its rerun.
const KEPT_FOR: Duration = Duration::from_secs(24 * 60 * 60);

shoal_store::stored_record! {
    /// The lower bound a stop set on a CI job, which its reruns take.
    pub(crate) JobBoundKind(StoredBound) kind hub_pool_job_bounds {
        fn key(stored: &StoredBound) -> Key {
            bound_key(&stored.run, &stored.name)
        }
    }
    schema = crate::SCHEMA;
    writer = JobBoundWriter;
    samples = tests::bounds();
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredBound {
    run: ItemRef,
    name: String,
    bytes: u64,
    stopped_at: UnixTime,
}

fn bound_key(run: &ItemRef, name: &str) -> Key {
    Key::of(&[run.url(), name])
}

/// Keep `bound`, which a stop at `now` set, raising the bound the hub keeps
/// for its job, if any.
pub(super) fn keep(tx: &Write<'_>, bound: &JobLowerBound, now: UnixTime) {
    let key = bound_key(&bound.run, &bound.name);
    let kept = tx.state().get::<JobBoundKind>(&key).map(|kept| kept.bytes);
    let stored = StoredBound {
        run: bound.run.clone(),
        name: bound.name.clone(),
        bytes: kept.map_or(bound.bytes, |kept| kept.max(bound.bytes)),
        stopped_at: now,
    };
    tx.put(&JobBoundWriter::new(), stored);
}

/// The bounds the hub keeps as of `now`, forgetting those kept past
/// [`KEPT_FOR`].
pub(super) fn current(tx: &Write<'_>, now: UnixTime) -> Vec<Bound> {
    let state = tx.state();
    let mut bounds = Vec::new();
    for stored in state.all::<JobBoundKind>() {
        if now.duration_since(stored.stopped_at) >= KEPT_FOR {
            tx.remove(
                &JobBoundWriter::new(),
                &bound_key(&stored.run, &stored.name),
            );
            continue;
        }
        bounds.push(Bound {
            run: stored.run.clone(),
            name: stored.name.clone(),
            bytes: stored.bytes,
        });
    }
    bounds
}

#[cfg(test)]
mod tests;
