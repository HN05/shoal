//! How long until each of this machine's seeds holds its default branch's
//! tip, which its capacity reports and bids carry for placement, as
//! `docs/design/hub.md#capacity-reports` says.
use shoal_daemon_base::run_usage::{RunKey, median_duration};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::placement::snapshot::SeedDelay;

use crate::{Hub, daemon::Daemon, time::UnixTime};

impl Hub {
    /// How long until this machine's seed of `repository` holds its
    /// default branch's tip, none where it cannot tell.
    pub(crate) fn seed_delay(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
    ) -> Option<SeedDelay> {
        let now = UnixTime::now();
        let key = (repository, &RunKey::SeedBuild);
        let build = median_duration(&self.store.state(), key, now);
        daemon.seeds().seed_progress(repository)?.delay(build, now)
    }
}
