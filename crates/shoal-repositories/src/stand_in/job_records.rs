//! No CI job to rerun.
use shoal_ids::repository_ids::RepositoryId;

use crate::daemon::JobRecords;

/// No job waits to rerun.
pub(super) struct NoReruns;

impl JobRecords for NoReruns {
    fn reruns_in(&self, _: &shoal_store::State, _: &RepositoryId) -> bool {
        false
    }
}
