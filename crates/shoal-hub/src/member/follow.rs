//! Following the hub's version once the hub refuses this machine's.
use std::{sync::Mutex, time::Duration};

use anyhow::Result;
use shoal_core::update::{
    self, HOMEBREW_UPGRADE, Homebrew, Installation, Installed, RELEASES, Target,
};
use shoal_protocol::hub::link::Updates;
use tokio::time::Instant;

use shoal_daemon_base::notifications::About;
use shoal_protocol::alerts::AlertKind;

use crate::{Hub, daemon::Daemon, log};

/// How long this machine waits before acting again on a version it did not
/// install.
const RETRY: Duration = Duration::from_secs(60 * 60);

/// What a machine that runs another version than the hub's does meanwhile.
const STAYS: &str = "so this machine stays off the hub until it runs that version";

/// The hub's version this machine last acted on.
#[derive(Default)]
pub(super) struct Followed(Mutex<Option<Last>>);

struct Last {
    version: String,
    at: Instant,
    installed: bool,
}

impl Followed {
    /// Whether to act on `version` now, which it then is not for
    /// [`RETRY`], nor ever again once installed.
    fn take(&self, version: &str) -> bool {
        let mut last = self.0.lock().unwrap();
        let due = match &*last {
            Some(last) if last.version == version => !last.installed && last.at.elapsed() >= RETRY,
            _ => true,
        };
        if due {
            *last = Some(Last {
                version: version.to_owned(),
                at: Instant::now(),
                installed: false,
            });
        }
        due
    }

    fn installed(&self, version: &str) {
        if let Some(last) = &mut *self.0.lock().unwrap()
            && last.version == version
        {
            last.installed = true;
        }
    }
}

/// How this machine follows the hub to another version.
#[derive(Debug, PartialEq)]
enum Way {
    /// Shoal installs it over this installation.
    Install(Installation),
    /// Homebrew installs it, once its tap offers it.
    Upgrade(Homebrew),
    /// The user does, with Homebrew.
    Homebrew,
    /// The user does, with `shoal update --version`, for `why`.
    Manual { why: &'static str },
}

/// How an `installed` Shoal follows the hub, with `[machine.hub]
/// auto_update` as `auto_update` sets it, from a `development` build or a
/// release.
fn way(auto_update: bool, development: bool, installed: Installed) -> Way {
    match installed {
        Installed::Homebrew(_) if development || !auto_update => Way::Homebrew,
        Installed::Homebrew(homebrew) => Way::Upgrade(homebrew),
        Installed::Downloaded(_) if development => Way::Manual {
            why: "this is a development build",
        },
        Installed::Downloaded(_) if !auto_update => Way::Manual {
            why: "[machine.hub] auto_update is off here",
        },
        Installed::Downloaded(installation) => Way::Install(installation),
    }
}

/// Whether a release whose newest state schema is `schema` reads the state
/// this machine's daemon keeps: an older one cannot start on state a newer
/// release migrated past it.
pub(super) fn reads_state(schema: i64) -> bool {
    schema >= shoal_store::SCHEMA_VERSION
}

/// Whether Homebrew can bring this machine to `version`: it only ever
/// upgrades, so never to a release older than the one running here.
fn homebrew_reaches(version: &str) -> bool {
    !update::is_newer(env!("CARGO_PKG_VERSION"), version).unwrap_or(false)
}

/// What brings this machine to `version`, as a join refused for another
/// version tells the user.
pub(super) fn join_advice(version: &str) -> String {
    match Installed::current() {
        Ok(Installed::Homebrew(_)) if !homebrew_reaches(version) => {
            "update the hub, then join again".to_owned()
        }
        Ok(Installed::Homebrew(_)) => format!("run {HOMEBREW_UPGRADE} here, then join again"),
        _ => format!("run shoal update --version {version} here, then join again"),
    }
}

impl Way {
    /// How the hub's alert about this machine names its update.
    fn updates(&self) -> Updates {
        match self {
            Self::Install(_) => Updates::Follows,
            Self::Upgrade(_) => Updates::HomebrewFollows,
            Self::Homebrew => Updates::Homebrew,
            Self::Manual { .. } => Updates::Manual,
        }
    }
}

impl Hub {
    /// How this machine follows the hub's version.
    fn way(&self, daemon: &dyn Daemon) -> Result<Way> {
        let auto_update = self.hub_settings(daemon).is_some_and(|hub| hub.auto_update);
        let installed = Installed::current()?;
        Ok(way(auto_update, cfg!(debug_assertions), installed))
    }

    /// How this machine comes to run the hub's version, as its hello
    /// states it.
    pub(super) fn updates(&self, daemon: &dyn Daemon) -> Updates {
        self.way(daemon)
            .map_or(Updates::Manual, |way| way.updates())
    }

    /// Follow the hub to its `version`, whose newest state schema is
    /// `schema`, at most once per [`RETRY`].
    pub(super) async fn follow_hub(&self, daemon: &dyn Daemon, version: &str, schema: i64) {
        if !self.member.followed.take(version) {
            return;
        }
        let message = match self.way(daemon) {
            _ if !reads_state(schema) => Some(format!(
                "The hub runs Shoal {version}, older than this machine's {}, which cannot read the state this machine keeps, {STAYS}: run shoal update on the hub, or shoal hub update from a machine connected to it",
                env!("CARGO_PKG_VERSION")
            )),
            Ok(Way::Install(installation)) => {
                let installed = self.install_hub_version(&installation, version).await;
                self.left_after_install(
                    version,
                    installed,
                    &format!("run shoal update --version {version} here"),
                )
            }
            Ok(Way::Upgrade(_) | Way::Homebrew) if !homebrew_reaches(version) => Some(format!(
                "The hub runs Shoal {version}, older than this machine's {}, which Homebrew never installs, {STAYS}: run shoal update on the hub, or shoal hub update from a machine connected to it",
                env!("CARGO_PKG_VERSION")
            )),
            Ok(Way::Upgrade(homebrew)) => self.upgrade_to_hub_version(&homebrew, version).await,
            Ok(Way::Homebrew) => Some(format!(
                "The hub runs Shoal {version}, and Homebrew installed Shoal here, {STAYS}: run {HOMEBREW_UPGRADE}"
            )),
            Ok(Way::Manual { why }) => Some(format!(
                "The hub runs Shoal {version}, and {why}, {STAYS}: run shoal update --version {version}"
            )),
            Err(error) => Some(format!(
                "The hub runs Shoal {version}, {STAYS}, and Shoal could not tell how it was installed here: {error:#}"
            )),
        };
        let Some(message) = message else {
            return;
        };
        log!("hub: {message}");
        self.notify(daemon, About::named(None), AlertKind::HubRefused, message)
            .await;
    }

    /// What is left to do once this machine tried to install the hub's
    /// `version`, which `installed` says, and `manual` does by hand: nothing
    /// once the daemon restarts on it.
    fn left_after_install(
        &self,
        version: &str,
        installed: Result<()>,
        manual: &str,
    ) -> Option<String> {
        match installed {
            Ok(()) if self.member.restarts() => None,
            Ok(()) => Some(format!(
                "Shoal installed {version}, the hub's version, but this daemon runs in the foreground, {STAYS}: restart it"
            )),
            Err(error) => Some(format!(
                "Shoal could not install {version}, the hub's version, {STAYS}: {error:#}; {manual}"
            )),
        }
    }

    /// Have Homebrew install the hub's `version` when its tap offers that
    /// one, and what is then left to do.
    async fn upgrade_to_hub_version(&self, homebrew: &Homebrew, version: &str) -> Option<String> {
        // Held until brew ends: it relinks Shoal before it finishes, and the
        // daemon's restart on the new binary would kill it.
        let _pass = self.gates.background_pass().await;
        let manual = format!("run {HOMEBREW_UPGRADE} once Homebrew offers {version}");
        let offered = match homebrew.offered().await {
            Ok(offered) => offered,
            Err(error) => return self.left_after_install(version, Err(error), &manual),
        };
        if offered == version {
            let upgraded = self.upgrade_homebrew(homebrew, version).await;
            return self.left_after_install(version, upgraded, &manual);
        }
        Some(if update::is_newer(&offered, version).unwrap_or(false) {
            format!(
                "The hub runs Shoal {version}, and Homebrew offers only the newer {offered}, {STAYS}: run shoal update on the hub, or shoal hub update from a machine connected to it"
            )
        } else {
            format!(
                "The hub runs Shoal {version}, which Homebrew does not offer yet, {STAYS}: Shoal tries again within an hour, or {manual}"
            )
        })
    }

    /// Have Homebrew install `version`, the hub's, which its tap offers.
    async fn upgrade_homebrew(&self, homebrew: &Homebrew, version: &str) -> Result<()> {
        log!("hub: upgrading Shoal to {version}, the hub's version, with Homebrew");
        homebrew.upgrade().await?;
        self.member.followed.installed(version);
        log!("hub: Homebrew installed Shoal {version}, the hub's version");
        Ok(())
    }

    /// Install the hub's `version` over `installation`.
    async fn install_hub_version(&self, installation: &Installation, version: &str) -> Result<()> {
        log!("hub: installing Shoal {version}, the hub's version");
        let target = Target::Exact(version.to_owned());
        update::update(RELEASES, installation, &target).await?;
        self.member.followed.installed(version);
        log!("hub: installed Shoal {version}, the hub's version");
        Ok(())
    }
}

#[cfg(test)]
mod tests;
