//! The runner's records that the daemon's tests record or read without the
//! runner.
use anyhow::Result;
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId};
use shoal_store::Write;

pub use crate::jobs::claimed::records::Claim;
pub use crate::jobs::reruns::records::StoppedJob;
use crate::jobs::{Registration, claimed, registration, reruns};

/// Record `registration` as the runner of the repository `id`.
pub fn registered_runner(
    tx: &Write<'_>,
    id: &RepositoryId,
    registration: &Registration,
) -> Result<()> {
    registration::records::keep(tx, id, registration)
}

/// Record `job` as stopped, waiting to rerun.
pub fn stopped_job(tx: &Write<'_>, job: &StoppedJob) -> Result<()> {
    reruns::records::keep(tx, job)
}

/// The jobs waiting to rerun.
pub fn stopped_jobs(state: &shoal_store::State) -> Vec<StoppedJob> {
    reruns::records::stopped(state)
}

/// How many jobs the runner left to other runners.
pub fn passed_jobs(state: &shoal_store::State) -> usize {
    state
        .all::<crate::jobs::passed_over::PassedJobKind>()
        .count()
}

/// The jobs the runner claimed, in the order it claimed them.
pub fn claims(state: &shoal_store::State) -> Vec<Claim> {
    claimed::records::claims(state)
}

/// Change the claimed job `id` with `change`, as the runner would.
pub fn amend_claim(
    tx: &Write<'_>,
    id: &QueueEntryId,
    change: impl FnOnce(&mut Claim),
) -> Result<()> {
    claimed::records::amend(tx, id, change)
}

/// How many runs the trigger `name` of `scope` keeps.
pub fn trigger_runs(state: &shoal_store::State, scope: &str, name: &str) -> usize {
    crate::triggers::state::records::runs(state, scope, name).len()
}

/// Save a complete `actions/cache` entry of `key` in `repository`, last
/// used at `used_at`, and return the directory deleting it removes.
pub fn saved_actions_entry(
    repository: &shoal_protocol::model::Repository,
    key: &str,
    used_at: crate::time::UnixTime,
) -> Result<std::path::PathBuf> {
    crate::actions_cache::save_entry(repository, key, used_at)
}
