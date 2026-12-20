use shoal_protocol::model::QueuedJob;

/// A bound belongs to its job alone, so another job takes none.
pub(super) fn with_bound_of(mut job: QueuedJob, from: &QueuedJob) -> QueuedJob {
    let same = job.job.run == from.job.run && job.job.name == from.job.name;
    job.lower_bound = from.lower_bound.filter(|_| same);
    job
}

#[cfg(test)]
mod tests;
