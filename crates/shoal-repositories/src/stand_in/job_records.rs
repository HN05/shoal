use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};

use crate::daemon::JobRecords;

pub(super) struct NoReruns;

impl JobRecords for NoReruns {
    fn reruns_in(&self, _: &shoal_store::State, _: &RepositoryId) -> bool {
        false
    }

    fn claimed(&self, _: &shoal_store::State, _: &SpaceId) -> bool {
        false
    }
}
