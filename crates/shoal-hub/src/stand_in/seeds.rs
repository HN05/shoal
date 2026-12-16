//! The seeds of the repositories a test registers, which stand where the
//! test says.
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::placement::snapshot::SeedProgress;

use super::Recorded;
use crate::daemon::Seeds;

impl Seeds for Recorded {
    fn seed_progress(&self, repository: &RepositoryId) -> Option<SeedProgress> {
        self.seeds.lock().unwrap().get(repository).copied()
    }
}
