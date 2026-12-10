//! A machine's switch to the release it staged, which the hub sends just
//! before it restarts onto that release.
use shoal_core::update::way::Way;
use shoal_daemon_base::notifications::About;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::alerts::AlertKind;

use super::{follow::reads_state, stage::Notice};
use crate::{Hub, daemon::Daemon, log, membership};

/// The hub's switch to the release of `notice`, which this machine heard
/// as `member`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Switch {
    pub notice: Notice,
    pub member: MemberId,
}

impl Hub {
    /// As a machine: hear the hub's switch to `version`. A machine that
    /// holds the notice of its stage lets it go, so a restart onto a
    /// release Homebrew put in place runs, and installs the copy it staged.
    pub(crate) fn hear_switch(&self, version: &str) {
        let Some(notice) = self.member.switches_from(version) else {
            log!("hub: the hub switches to Shoal {version}, which this machine holds no notice of");
            return;
        };
        let Some(joined) = membership::load(&self.store.state()) else {
            return;
        };
        log!("hub: the hub switches to Shoal {version}");
        self.member.switch(Switch {
            notice,
            member: joined.membership.member,
        });
    }

    /// As a machine: make each switch the hub sends, one at a time.
    pub(crate) async fn keep_switching(&self, daemon: &dyn Daemon) {
        loop {
            self.member.switching.notified().await;
            if let Some(switch) = self.member.take_switch() {
                self.switch_here(daemon, switch).await;
            }
        }
    }

    /// Install the copy of the release `switch` names that this machine
    /// staged, onto which its daemon then restarts. One Homebrew installed
    /// has the release in place already. One that staged nothing follows
    /// once the hub refuses it.
    async fn switch_here(&self, daemon: &dyn Daemon, switch: Switch) {
        let Switch { notice, member } = switch;
        let version = &notice.version;
        if !reads_state(notice.schema, self.store.state_version()) {
            return;
        }
        let Ok(Way::Install(installation)) = self.way(daemon) else {
            return;
        };
        let _turn = self.rollouts.kept_release.lock().await;
        let installed = self
            .install_kept_hub_version(&installation, &member, version)
            .await;
        let message = match installed {
            Ok(true) if !self.member.restarts() => format!(
                "Shoal installed {version}, which the hub switched to, but this daemon runs in the foreground, so this machine stays off the hub until it runs that version: restart it"
            ),
            Ok(_) => return,
            Err(error) => {
                log!(
                    "hub: could not switch to Shoal {version}, so this machine follows once the hub refuses it: {error:#}"
                );
                return;
            }
        };
        log!("hub: {message}");
        self.notify(daemon, About::named(None), AlertKind::HubRefused, message)
            .await;
    }
}

#[cfg(test)]
mod tests;
