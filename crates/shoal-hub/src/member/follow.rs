use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::Result;
use shoal_core::{
    paths::StateFiles as _,
    update::{
        HOMEBREW_UPGRADE, Installation, Installed, RELEASES, Release, StagedRelease, Target,
        platform,
        way::{Way, way},
    },
};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::link::Updates;
use tokio::time::Instant;

use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_protocol::alerts::AlertKind;

use crate::{
    Hub,
    daemon::Daemon,
    log,
    membership::{self, Joined},
    rollouts::homebrew_reaches,
    updating::HubRelease,
};

const RETRY: Duration = Duration::from_secs(60 * 60);

/// Follows run one at a time, since each stages its release in the same
/// place.
#[derive(Default)]
pub(super) struct Followed {
    last: Mutex<Option<Last>>,
    running: tokio::sync::Mutex<()>,
}

struct Last {
    version: String,
    at: Instant,
    installed: bool,
}

impl Followed {
    fn take(&self, version: &str) -> bool {
        let mut last = self.last.lock().unwrap();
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

    /// The check and `install` are one step, which
    /// no refusal or welcome comes between.
    fn install_unless_superseded(
        &self,
        installing: Installing,
        version: &str,
        install: impl FnOnce() -> Result<()>,
    ) -> Result<bool> {
        let last = self.last.lock().unwrap();
        let latest = (last.as_ref()).is_some_and(|last| last.version == version);
        if installing == Installing::Refused && !latest {
            return Ok(false);
        }
        install()?;
        Ok(true)
    }

    pub(super) fn welcomed(&self) {
        *self.last.lock().unwrap() = None;
    }

    fn installed(&self, version: &str) {
        if let Some(last) = &mut *self.last.lock().unwrap()
            && last.version == version
        {
            last.installed = true;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Installing {
    Refused,
    Switched,
}

/// An older release cannot start on
/// state a newer release migrated past it.
pub(crate) fn reads_state(schema: i64, own: i64) -> bool {
    schema >= own
}

fn still_follows(joined: Option<&Joined>, member: Option<&MemberId>) -> bool {
    joined.is_some_and(|joined| !joined.revoked && Some(&joined.membership.member) == member)
}

pub(super) fn join_advice(version: &str) -> String {
    match Installed::current() {
        Ok(Installed::Homebrew) if !homebrew_reaches(version) => {
            "update the hub, then join again".to_owned()
        }
        Ok(Installed::Homebrew) => format!("run {HOMEBREW_UPGRADE} here, then join again"),
        _ => format!("run shoal update --version {version} here, then join again"),
    }
}

fn updates(way: &Way) -> Updates {
    match way {
        Way::Install(_) => Updates::Follows,
        Way::Homebrew => Updates::Homebrew,
        Way::Manual { .. } => Updates::Manual,
    }
}

impl Hub {
    async fn homebrew_installed(&self, version: &str) -> bool {
        crate::rollouts::installed_version()
            .await
            .is_ok_and(|installed| installed == version)
    }

    pub(super) fn way(&self, daemon: &dyn Daemon) -> Result<Way> {
        let auto_update =
            daemon.settings().acts_on_global_config() && self.config.current().machine.auto_update;
        let installed = Installed::current()?;
        Ok(way(auto_update, cfg!(debug_assertions), installed))
    }

    pub(super) fn updates(&self, daemon: &dyn Daemon) -> Updates {
        self.way(daemon)
            .map_or(Updates::Manual, |way| updates(&way))
    }

    /// A download may outlast the silence after which the hub
    /// counts the machine dark, so the link goes on proving its key to the
    /// hub meanwhile.
    pub(super) fn follow_hub_meanwhile(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        member: Option<&MemberId>,
        release: HubRelease,
    ) {
        // Taken in the order the refusals came, so a follow that waits
        // knows whether a later refusal superseded it.
        if !self.member.followed.take(&release.version) {
            return;
        }
        let (hub, daemon, member) = (self.clone(), daemon.clone(), member.cloned());
        tokio::spawn(async move {
            let _running = hub.member.followed.running.lock().await;
            let HubRelease { version, schema } = release;
            (hub.follow_hub(&*daemon, member.as_ref(), &version, schema)).await;
        });
    }

    async fn follow_hub(
        &self,
        daemon: &dyn Daemon,
        member: Option<&MemberId>,
        version: &str,
        schema: i64,
    ) {
        let stays = "so this machine stays off the hub until it runs that version";
        let update_hub =
            || "Run shoal update on the hub, or on a machine connected to it".to_owned();
        let update_here = || format!("Run shoal update --version {version} here");
        let (message, step) = match self.way(daemon) {
            _ if !reads_state(schema, self.store.state_version()) => {
                let message = format!(
                    "The hub runs Shoal {version}, older than this machine's {}, which cannot read the state this machine keeps, {stays}",
                    env!("CARGO_PKG_VERSION")
                );
                (message, Some(update_hub()))
            }
            Ok(Way::Install(installation)) => {
                match (self.install_hub_version(&installation, member, version)).await {
                    Ok(false) => return,
                    Ok(true) if self.member.restarts() => return,
                    Ok(true) => {
                        let message = format!(
                            "Shoal installed {version}, the hub's version, but this daemon runs in the foreground, {stays}"
                        );
                        (message, Some("Restart the daemon".to_owned()))
                    }
                    Err(error) => {
                        let message = format!(
                            "Shoal could not install {version}, the hub's version, {stays}: {error:#}"
                        );
                        (message, Some(update_here()))
                    }
                }
            }
            Ok(Way::Homebrew) if self.homebrew_installed(version).await => return,
            Ok(Way::Homebrew) if !homebrew_reaches(version) => {
                let message = format!(
                    "The hub runs Shoal {version}, older than this machine's {}, which Homebrew never installs, {stays}",
                    env!("CARGO_PKG_VERSION")
                );
                (message, Some(update_hub()))
            }
            Ok(Way::Homebrew) => {
                let message = format!(
                    "The hub runs Shoal {version}, and Homebrew installed Shoal here, {stays}"
                );
                (message, Some(format!("Run {HOMEBREW_UPGRADE}")))
            }
            Ok(Way::Manual { why }) => {
                let message = format!("The hub runs Shoal {version}, and {why}, {stays}");
                (message, Some(update_here()))
            }
            Err(error) => {
                let message = format!(
                    "The hub runs Shoal {version}, {stays}, and Shoal could not tell how it was installed here: {error:#}"
                );
                (message, None)
            }
        };
        log!("hub: {message}");
        let mut news = NewAlert::shoal(AlertKind::HubRefused, About::default(), message);
        news.owner_step = step;
        self.notifications.notify(daemon.coordinators(), news).await;
    }

    async fn install_hub_version(
        &self,
        installation: &Installation,
        member: Option<&MemberId>,
        version: &str,
    ) -> Result<bool> {
        log!("hub: installing Shoal {version}, the hub's version");
        let staged = self.stage_hub_version(installation, version).await?;
        (self.install_staged(staged, member, version, Installing::Refused)).await
    }

    pub(super) async fn install_kept_hub_version(
        &self,
        installation: &Installation,
        member: &MemberId,
        version: &str,
    ) -> Result<bool> {
        let kept = self.paths.staged_release();
        let suffix = installation.asset_suffix(&platform()?);
        let Some(release) = Release::kept(&kept, &suffix, version)? else {
            return Ok(false);
        };
        let staged = release.stage_kept(&kept, installation).await?;
        let installing = Installing::Switched;
        (self.install_staged(Some(staged), Some(member), version, installing)).await
    }

    async fn install_staged(
        &self,
        staged: Option<StagedRelease<'_>>,
        member: Option<&MemberId>,
        version: &str,
        installing: Installing,
    ) -> Result<bool> {
        if let Some(staged) = staged {
            // The download takes a while, in which this machine may leave
            // the hub and join one that runs an older release. A join holds
            // the membership before it records it, so deciding again under
            // that hold sees every join and leave, and none starts until the
            // release is in place.
            let _membership = self.hold_membership().await?;
            let joined = membership::load(&self.store.state());
            if !still_follows(joined.as_ref(), member) {
                log!(
                    "hub: left Shoal {version} uninstalled, since this machine is no longer the member that heard of it"
                );
                return Ok(false);
            }
            let followed = &self.member.followed;
            if !followed.install_unless_superseded(installing, version, || staged.install())? {
                log!(
                    "hub: left Shoal {version} uninstalled, since the hub welcomed this machine or refused it for another release since"
                );
                return Ok(false);
            }
        }
        self.discard_staged();
        self.member.followed.installed(version);
        log!("hub: installed Shoal {version}, the hub's version");
        Ok(true)
    }

    async fn stage_hub_version<'a>(
        &self,
        installation: &'a Installation,
        version: &str,
    ) -> Result<Option<StagedRelease<'a>>> {
        let kept = self.paths.staged_release();
        let suffix = installation.asset_suffix(&platform()?);
        if let Some(release) = Release::kept(&kept, &suffix, version)? {
            return release.stage_kept(&kept, installation).await.map(Some);
        }
        let target = Target::Exact(version.to_owned());
        let release = Release::of(&self.http, RELEASES, installation, &target).await?;
        release
            .stage_replacing(&self.http, installation, &target)
            .await
    }
}

#[cfg(test)]
mod tests;
