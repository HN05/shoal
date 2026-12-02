//! The runner's rows that the daemon's tests record without the runner.
use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::Write;

pub use crate::jobs::reruns::records::StoppedJob;
use crate::jobs::{Registration, registration, reruns};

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
