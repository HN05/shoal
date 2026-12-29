use anyhow::Result;
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId};
use shoal_store::Write;

pub use crate::jobs::claimed::records::Claim;
pub use crate::jobs::reruns::records::StoppedJob;
use crate::jobs::{Registration, claimed, registration, reruns};

pub fn registered_runner(
    tx: &Write<'_>,
    id: &RepositoryId,
    registration: &Registration,
) -> Result<()> {
    registration::records::keep(tx, id, registration)
}

pub fn claimed_job(tx: &Write<'_>, claim: &Claim) -> Result<()> {
    claimed::records::add(tx, claim)
}

pub fn stopped_job(tx: &Write<'_>, job: &StoppedJob) -> Result<()> {
    reruns::records::keep(tx, job)
}

pub fn stopped_jobs(state: &shoal_store::State) -> Vec<StoppedJob> {
    reruns::records::stopped(state)
}

pub fn passed_jobs(state: &shoal_store::State) -> usize {
    state
        .all::<crate::jobs::passed_over::PassedJobKind>()
        .count()
}

pub fn claims(state: &shoal_store::State) -> Vec<Claim> {
    claimed::records::claims(state)
}

pub fn amend_claim(
    tx: &Write<'_>,
    id: &QueueEntryId,
    change: impl FnOnce(&mut Claim),
) -> Result<()> {
    claimed::records::amend(tx, id, change)
}

pub fn trigger_runs(state: &shoal_store::State, scope: &str, name: &str) -> usize {
    crate::triggers::state::records::runs(state, scope, name).len()
}

pub fn saved_actions_entry(
    repository: &shoal_protocol::model::Repository,
    key: &str,
    used_at: crate::time::UnixTime,
) -> Result<std::path::PathBuf> {
    crate::actions_cache::save_entry(repository, key, used_at)
}
