//! The hub's records of the CI jobs in its pool: a record per job that goes
//! with its pooled task, keyed by its space and unique by its repository's
//! origin and the forge's handle, and the jobs the pool removed lately.
use std::collections::{BTreeMap, HashSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{numbering::Revision, pool::JobKey};
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use super::decide;
use crate::pool::records::PoolKind;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// A CI job in the pool, which goes with its pooled task.
    pub(crate) PooledJobKind(StoredJob) kind hub_pool_jobs {
        const REFERENCES: &'static [Reference<StoredJob>] = &[Reference::kind::<PoolKind>(
            "space",
            |stored| Some(Key::new(stored.space_id.as_str())),
            OnRemove::Cascade,
        )];
        const UNIQUE: &'static [Index<StoredJob>] = &[BY_HANDLE];
        const INDEXES: &'static [Index<StoredJob>] = &[JOBS_OF];

        fn key(stored: &StoredJob) -> Key {
            Key::new(stored.space_id.as_str())
        }

        fn space(stored: &StoredJob) -> Option<SpaceId> {
            Some(stored.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = PooledJobWriter;
    samples = tests::jobs();
}

shoal_store::stored_record! {
    /// A job the pool removed, and when.
    pub(crate) GoneJobKind(GoneJob) kind hub_pool_gone_jobs {
        const INDEXES: &'static [Index<GoneJob>] = &[GONE_OF];

        fn key(gone: &GoneJob) -> Key {
            Key::of(&[&gone.origin, &gone.handle])
        }
    }
    schema = crate::SCHEMA;
    writer = GoneJobWriter;
    samples = vec![GoneJob {
        origin: "forge.example/team/repo".to_owned(),
        handle: "h0".to_owned(),
        removed_at: UnixTime::from_seconds(1_700_000_000),
    }];
}

/// The pooled job of each origin and handle.
const BY_HANDLE: Index<StoredJob> = Index {
    name: "by_handle",
    key: |stored| Some(Key::of(&[&stored.origin, &stored.handle])),
};

/// The pooled jobs of each repository's origin.
const JOBS_OF: Index<StoredJob> = Index {
    name: "by_origin",
    key: |stored| Some(Key::new(stored.origin.as_str())),
};

/// The removed jobs of each repository's origin.
const GONE_OF: Index<GoneJob> = Index {
    name: "by_origin",
    key: |gone| Some(Key::new(gone.origin.as_str())),
};

/// A pooled job's space and key, with what the hub keeps of it.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredJob {
    space_id: SpaceId,
    origin: String,
    handle: String,
    #[serde(flatten)]
    job: PooledJob,
}

/// Which revision of the pool last listed a pooled job, which recorded that
/// its claimer holds it, which keeps the record while the forge lists it,
/// and the spaces each reporting machine links its run to.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct PooledJob {
    pub(crate) seen_in: Revision,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) recorded_in: Option<Revision>,
    /// The spaces each machine's latest report links the job's run to,
    /// whose union reaches the job.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) links: BTreeMap<MemberId, RunLinks>,
}

/// The spaces a machine's latest report links a job's run to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct RunLinks {
    /// The `polled_after` of that report, so an older report of the
    /// machine, delivered later, changes nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) polled_after: Option<Revision>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) spaces: Vec<SpaceId>,
}

/// A job the pool removed: its repository's origin, its handle and when.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct GoneJob {
    origin: String,
    handle: String,
    removed_at: UnixTime,
}

/// A pooled job: its space, its key and what the hub keeps of it.
#[derive(Debug, Clone)]
pub(crate) struct JobRow {
    pub(crate) space: SpaceId,
    pub(crate) key: JobKey,
    pub(crate) job: PooledJob,
}

impl StoredJob {
    fn row(&self) -> JobRow {
        JobRow {
            space: self.space_id.clone(),
            key: JobKey {
                origin: self.origin.clone(),
                handle: self.handle.clone(),
            },
            job: self.job.clone(),
        }
    }
}

/// Record that the pooled space `space` holds the job of `key`, as `job`
/// says.
pub(crate) fn add(tx: &Write<'_>, space: &SpaceId, key: &JobKey, job: PooledJob) {
    let stored = StoredJob {
        space_id: space.clone(),
        origin: key.origin.clone(),
        handle: key.handle.clone(),
        job,
    };
    tx.put(&PooledJobWriter::new(), stored);
}

/// Replace what the hub keeps of the pooled job of `space`, if the pool
/// has it.
pub(crate) fn set(tx: &Write<'_>, space: &SpaceId, job: PooledJob) {
    let Some(mut stored) = tx
        .state()
        .get::<PooledJobKind>(&Key::new(space.as_str()))
        .cloned()
    else {
        return;
    };
    stored.job = job;
    tx.put(&PooledJobWriter::new(), stored);
}

/// The pooled jobs of the repository of `origin`.
pub(crate) fn of_origin(state: &State, origin: &str) -> Vec<JobRow> {
    let jobs = state.find::<PooledJobKind>(&JOBS_OF, &Key::new(origin));
    jobs.map(StoredJob::row).collect()
}

/// Every pooled job.
pub(crate) fn all(state: &State) -> Vec<JobRow> {
    state.all::<PooledJobKind>().map(StoredJob::row).collect()
}

/// The pooled job of `space`, none for a pooled start or a space the pool
/// has not.
pub(crate) fn of_space(state: &State, space: &SpaceId) -> Option<JobRow> {
    state
        .get::<PooledJobKind>(&Key::new(space.as_str()))
        .map(StoredJob::row)
}

/// Take the job of `space` out of the pool with its pooled task, and
/// remember it as removed at `now`. Returns its key, none where the pool
/// had no job there.
pub(crate) fn remove(tx: &Write<'_>, space: &SpaceId, now: UnixTime) -> Option<JobKey> {
    let row = of_space(&tx.state(), space)?;
    replace(tx, space);
    let gone = GoneJob {
        origin: row.key.origin.clone(),
        handle: row.key.handle.clone(),
        removed_at: now,
    };
    tx.put(&GoneJobWriter::new(), gone);
    Some(row.key)
}

/// Take the job of `space` out of the pool with its pooled task, as a
/// machine's own copy of the job replaces it, so the pool keeps it still.
pub(crate) fn replace(tx: &Write<'_>, space: &SpaceId) {
    // Gone at once, where the commit would remove it with its task, so the
    // rest of the transaction reads the pool without it.
    tx.remove(&PooledJobWriter::new(), &Key::new(space.as_str()));
    crate::pool::records::remove(tx, space);
}

/// The handles of the jobs of the repository of `origin` that the pool
/// removed lately, as of `now`, forgetting those it no longer remembers.
pub(crate) fn gone(tx: &Write<'_>, origin: &str, now: UnixTime) -> HashSet<String> {
    let state = tx.state();
    let mut gone = HashSet::new();
    for job in state.find::<GoneJobKind>(&GONE_OF, &Key::new(origin)) {
        if decide::remembered(job.removed_at, now) {
            gone.insert(job.handle.clone());
        } else {
            tx.remove(&GoneJobWriter::new(), &Key::of(&[&job.origin, &job.handle]));
        }
    }
    gone
}

#[cfg(test)]
mod tests;
