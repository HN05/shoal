use std::collections::{BTreeMap, HashSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{numbering::Revision, pool::JobKey};
use shoal_protocol::repository::OriginKey;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use super::decide;
use crate::pool::records::PoolKind;
use crate::time::UnixTime;

shoal_store::stored_record! {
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
    pub(crate) GoneJobKind(GoneJob) kind hub_pool_gone_jobs {
        const INDEXES: &'static [Index<GoneJob>] = &[GONE_OF];

        fn key(gone: &GoneJob) -> Key {
            Key::of(&[gone.origin.as_str(), &gone.handle])
        }
    }
    schema = crate::SCHEMA;
    writer = GoneJobWriter;
    samples = vec![GoneJob {
        origin: OriginKey::stored("forge.example/team/repo"),
        handle: "h0".to_owned(),
        removed_at: UnixTime::from_seconds(1_700_000_000),
    }];
}

const BY_HANDLE: Index<StoredJob> = Index {
    name: "by_handle",
    key: |stored| Some(Key::of(&[stored.origin.as_str(), &stored.handle])),
};

const JOBS_OF: Index<StoredJob> = Index {
    name: "by_origin",
    key: |stored| Some(Key::new(stored.origin.as_str())),
};

const GONE_OF: Index<GoneJob> = Index {
    name: "by_origin",
    key: |gone| Some(Key::new(gone.origin.as_str())),
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredJob {
    space_id: SpaceId,
    origin: OriginKey,
    handle: String,
    #[serde(flatten)]
    job: PooledJob,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct PooledJob {
    pub(crate) seen_in: Revision,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) recorded_in: Option<Revision>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) links: BTreeMap<MemberId, RunLinks>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct RunLinks {
    /// Kept so an older report of the
    /// machine, delivered later, changes nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) polled_after: Option<Revision>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) spaces: Vec<SpaceId>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct GoneJob {
    origin: OriginKey,
    handle: String,
    removed_at: UnixTime,
}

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

pub(crate) fn add(tx: &Write<'_>, space: &SpaceId, key: &JobKey, job: PooledJob) {
    let stored = StoredJob {
        space_id: space.clone(),
        origin: key.origin.clone(),
        handle: key.handle.clone(),
        job,
    };
    tx.put(&PooledJobWriter::new(), stored);
}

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

pub(crate) fn of_origin(state: &State, origin: &OriginKey) -> Vec<JobRow> {
    let jobs = state.find::<PooledJobKind>(&JOBS_OF, &Key::new(origin.as_str()));
    jobs.map(StoredJob::row).collect()
}

pub(crate) fn all(state: &State) -> Vec<JobRow> {
    state.all::<PooledJobKind>().map(StoredJob::row).collect()
}

pub(crate) fn of_space(state: &State, space: &SpaceId) -> Option<JobRow> {
    state
        .get::<PooledJobKind>(&Key::new(space.as_str()))
        .map(StoredJob::row)
}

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

pub(crate) fn replace(tx: &Write<'_>, space: &SpaceId) {
    // Gone at once, where the commit would remove it with its task, so the
    // rest of the transaction reads the pool without it.
    tx.remove(&PooledJobWriter::new(), &Key::new(space.as_str()));
    crate::pool::records::remove(tx, space);
}

pub(crate) fn gone(tx: &Write<'_>, origin: &OriginKey, now: UnixTime) -> HashSet<String> {
    let state = tx.state();
    let mut gone = HashSet::new();
    for job in state.find::<GoneJobKind>(&GONE_OF, &Key::new(origin.as_str())) {
        if decide::remembered(job.removed_at, now) {
            gone.insert(job.handle.clone());
        } else {
            tx.remove(
                &GoneJobWriter::new(),
                &Key::of(&[job.origin.as_str(), &job.handle]),
            );
        }
    }
    gone
}

#[cfg(test)]
mod tests;
