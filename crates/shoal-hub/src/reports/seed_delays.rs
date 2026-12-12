//! How long until each of this machine's seeds holds its default branch's
//! tip, which its capacity reports and bids carry for placement, as
//! `docs/design/hub.md#capacity-reports` says.
use std::time::Duration;

use shoal_daemon_base::run_usage::{RunKey, median_duration};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::placement::snapshot::SeedDelay;

use crate::{
    Hub,
    daemon::{Daemon, SeedProgress},
    time::UnixTime,
};

impl Hub {
    /// How long until this machine's seed of `repository` holds its
    /// default branch's tip, none where it cannot tell.
    pub(crate) fn seed_delay(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
    ) -> Option<SeedDelay> {
        let now = UnixTime::now();
        let progress = daemon.seeds().seed_progress(repository);
        let key = (repository, &RunKey::SeedBuild);
        let build = median_duration(&self.store.state(), key, now);
        seed_delay(progress, build, now)
    }
}

/// How long at `now` until a seed at `progress`, whose builds take
/// `build`, holds the tip: nothing for a current one, the rest of the
/// build that runs, and a whole build for one behind, whose build waits.
/// None without a seed, an estimate of its build or a build to come, as
/// after the tip's build failed.
fn seed_delay(
    progress: Option<SeedProgress>,
    build: Option<Duration>,
    now: UnixTime,
) -> Option<SeedDelay> {
    let delay = match progress? {
        SeedProgress::Current => Duration::ZERO,
        SeedProgress::Behind => build?,
        SeedProgress::Building { since } => build?.saturating_sub(now.duration_since(since)),
        SeedProgress::Failed => return None,
    };
    Some(SeedDelay::new(delay))
}

#[cfg(test)]
mod tests;
