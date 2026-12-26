//! How long until each of this machine's seeds holds its default branch's
//! tip, which its capacity reports and bids carry for placement, as
//! `docs/design/hub.md#capacity-reports` says.
use shoal_daemon_base::run_usage::{RunKey, median_duration};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::placement::snapshot::SeedDelay;

use crate::{Hub, daemon::Daemon, time::UnixTime};

impl Hub {
    /// How long until each of this machine's seeds of `repository` holds
    /// its default branch's tip: the longest of its warmed caches' delays,
    /// none where it keeps no seed or cannot tell one cache's.
    pub(crate) fn seed_delay(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
    ) -> Option<SeedDelay> {
        let now = UnixTime::now();
        let state = self.store.state();
        let delays =
            (daemon.seeds().seed_progress(repository).into_iter()).map(|(cache, progress)| {
                let key = RunKey::SeedBuild { cache };
                let build = median_duration(&state, (repository, &key), now);
                progress.delay(build, now)
            });
        delays.collect::<Option<Vec<_>>>()?.into_iter().max()
    }
}
