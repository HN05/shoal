use shoal_hub::daemon::Seeds;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::placement::snapshot::SeedProgress;
use shoal_repositories::seed::state::Progress;

use crate::daemon::Manager;

impl Seeds for Manager {
    fn seed_progress(&self, repository: &RepositoryId) -> Vec<(String, SeedProgress)> {
        let progresses = self.repositories.seeds().progresses(repository).into_iter();
        progresses
            .map(|(cache, progress)| (cache, seed_progress(progress)))
            .collect()
    }
}

fn seed_progress(progress: Progress) -> SeedProgress {
    match progress {
        Progress::Current => SeedProgress::Current,
        Progress::Behind => SeedProgress::Behind,
        Progress::Building { since } => SeedProgress::Building { since },
        Progress::Failed => SeedProgress::Failed,
    }
}
