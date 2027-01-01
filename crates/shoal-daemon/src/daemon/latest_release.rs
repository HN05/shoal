use std::{collections::HashSet, sync::Arc, time::Duration};

use anyhow::Error;
use shoal_core::update::{
    Installation, Installed, RELEASES, Release, Target,
    way::{Way, way},
};
use shoal_protocol::hub::HubRole;
use tokio::time::MissedTickBehavior;

use super::{Manager, auto_update::Executable, log, notifications::AlertKind};
use shoal_daemon_base::alerts::{About, NewAlert};

const CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);

pub(super) async fn run(
    manager: Arc<Manager>,
    executable: Option<Arc<Executable>>,
    http: shoal_http::Client,
) {
    let mut alerted = Alerted::default();
    let mut checks = tokio::time::interval(CHECK_INTERVAL);
    checks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        checks.tick().await;
        let installed = match manager.latest_release_target(executable.as_deref()).await {
            Some(Taking::Install(installation)) => {
                (manager.install_latest(&http, &installation, executable.as_deref())).await
            }
            Some(Taking::RollOut) => manager.roll_out_latest().await,
            None => continue,
        };
        match installed {
            Ok(Some(version)) => log!(
                "auto update: installed Shoal {version}; the daemon restarts onto it once its work allows"
            ),
            Ok(None) => {}
            Err(failure) => manager.report_update_failure(&mut alerted, failure).await,
        }
    }
}

#[derive(Debug, PartialEq)]
enum Taking {
    Install(Installation),
    RollOut,
}

#[derive(Debug, Clone, Copy)]
struct Situation {
    joined: bool,
    hub: bool,
    restarts: bool,
    replaced: bool,
}

/// A daemon that does not restart would leave the new release's commands
/// failing until someone restarts it. One that waits to restart still reports
/// the running release, so the check would install the new one again.
fn target(way: Way, situation: Situation) -> Option<Taking> {
    match way {
        Way::Install(_) if situation.hub && situation.restarts && !situation.replaced => {
            Some(Taking::RollOut)
        }
        Way::Install(installation)
            if !situation.joined && situation.restarts && !situation.replaced =>
        {
            Some(Taking::Install(installation))
        }
        Way::Install(_) | Way::Homebrew | Way::Manual { .. } => None,
    }
}

impl Manager {
    async fn latest_release_target(&self, executable: Option<&Executable>) -> Option<Taking> {
        let installed = (Installed::current())
            .inspect_err(|error| log!("auto update: installation not read: {error:#}"))
            .ok()?;
        let auto_update = self.acts_on_global_config() && self.config().machine.auto_update;
        let way = way(auto_update, cfg!(debug_assertions), installed);
        let role = (self.hub.hub_role(self).await)
            .inspect_err(|error| log!("auto update: hub role not read: {error:#}"))
            .ok()?;
        let situation = Situation {
            joined: matches!(role, Some(HubRole::Member { .. })),
            hub: matches!(role, Some(HubRole::Hub { .. })),
            restarts: executable.is_some(),
            replaced: executable.is_some_and(Executable::replaced),
        };
        target(way, situation)
    }

    async fn install_latest(
        &self,
        http: &shoal_http::Client,
        installation: &Installation,
        executable: Option<&Executable>,
    ) -> Result<Option<String>, Failure> {
        let release = (Release::of(http, RELEASES, installation, &Target::Latest).await)
            .map_err(Failure::Check)?;
        let failed = |error| Failure::Install {
            version: release.version().to_owned(),
            error,
        };
        let staged = (release
            .stage_replacing(http, installation, &Target::Latest)
            .await)
            .map_err(failed)?;
        let Some(staged) = staged else {
            return Ok(None);
        };
        // The download takes a while, in which the machine may join a hub,
        // the setting may go off or another update may replace the
        // executable: each leaves the release to the way it then takes. A
        // join holds the membership before it records it, so deciding again
        // under that hold sees every join, and none starts until the
        // release is in place.
        let _membership = (self.hub.hold_membership().await).map_err(failed)?;
        let taking = self.latest_release_target(executable).await;
        if !matches!(taking, Some(Taking::Install(still)) if &still == installation) {
            log!(
                "auto update: left Shoal {} uninstalled, since this machine no longer takes the latest release",
                release.version()
            );
            return Ok(None);
        }
        staged.install().map_err(failed)?;
        Ok(Some(release.version().to_owned()))
    }

    async fn roll_out_latest(&self) -> Result<Option<String>, Failure> {
        let updated = (self.hub.roll_out(Target::Latest).await).map_err(Failure::Check)?;
        if let Some(rollout) = updated.rollout {
            log!(
                "auto update: rolling Shoal {} out to the network",
                rollout.target
            );
        }
        Ok(None)
    }

    async fn report_update_failure(&self, alerted: &mut Alerted, failure: Failure) {
        let message = failure.message();
        log!("auto update: {message}");
        if alerted.first(failure.release()) {
            let news = NewAlert::shoal(AlertKind::UpdateFailed, About::default(), message)
                .for_owner(UPDATE_STEP);
            if let Err(error) = self.coordination.tell_machine(self, news).await {
                log!("auto update: failure not reported: {error:#}");
            }
        }
    }
}

const UPDATE_STEP: &str =
    "shoal update tries now, and [machine] auto_update = false stops these updates";

#[derive(Debug)]
enum Failure {
    Check(Error),
    Install { version: String, error: Error },
}

impl Failure {
    fn release(&self) -> Option<&str> {
        match self {
            Self::Check(_) => None,
            Self::Install { version, .. } => Some(version),
        }
    }

    fn message(&self) -> String {
        let retry = format!(
            "Shoal tries again every {} minutes",
            CHECK_INTERVAL.as_secs() / 60
        );
        match self {
            Self::Check(error) => {
                format!("Shoal could not look for a newer release: {error:#}. {retry}")
            }
            Self::Install { version, error } => {
                format!("Shoal could not install release {version}: {error:#}. {retry}")
            }
        }
    }
}

#[derive(Default)]
struct Alerted(HashSet<Option<String>>);

impl Alerted {
    fn first(&mut self, release: Option<&str>) -> bool {
        self.0.insert(release.map(str::to_owned))
    }
}

#[cfg(test)]
mod tests;
