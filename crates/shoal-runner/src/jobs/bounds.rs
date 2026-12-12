//! Which job a CI job's lower bound belongs to: the job of one run and
//! name, whatever attempt or record of it carries the bound.
use shoal_protocol::model::QueuedJob;

/// `job` with the lower bound `from` carries, where both are one job: of
/// the same run and name. A bound belongs to its job alone, so another job
/// takes none.
pub(super) fn with_bound_of(mut job: QueuedJob, from: &QueuedJob) -> QueuedJob {
    let same = job.job.run == from.job.run && job.job.name == from.job.name;
    job.lower_bound = from.lower_bound.filter(|_| same);
    job
}

#[cfg(test)]
mod tests;
