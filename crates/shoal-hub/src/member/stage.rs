//! A machine's side of its hub's rollout: it stages the release the hub's
//! notice names and reports where it stands.
use anyhow::{Context as _, Result, bail, ensure};
use shoal_core::update::HOMEBREW_UPGRADE;
use shoal_daemon_base::notifications::About;
use shoal_protocol::{
    alerts::AlertKind,
    hub::{
        link::{Call, HubVersion, Reply},
        rollouts::Stage,
    },
};

use super::follow::reads_state;
use crate::{Hub, daemon::Daemon, identity::verify, log, membership, rollouts::decide::Staging};

/// The hub's notice that its rollout stages `version`, whose state is at
/// version `schema`, which this machine holds until the hub cancels it or
/// the link ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Notice {
    pub version: String,
    pub schema: i64,
}

/// What this machine reports of `staging` its rollout's release, while it
/// keeps state at version `state`.
fn reported(staging: Staging, state: i64) -> Stage {
    match staging {
        Staging::Staged { schema } if !reads_state(schema, state) => Stage::CantRead { state },
        Staging::Staged { .. } => Stage::Staged,
        Staging::Not(stage) => stage,
    }
}

impl Hub {
    /// As a machine: hold the hub's notice that its rollout stages
    /// `release`, once the hub's signature of it for this machine checks.
    pub(crate) fn hear_stage(&self, release: HubVersion) -> Result<()> {
        let joined = membership::load(&self.store.state()).context("this machine joined no hub")?;
        let signed =
            HubVersion::staged(&release.version, release.schema, &joined.membership.member);
        ensure!(
            release.key == joined.hub_key && verify(&release.key, &signed, &release.signature),
            "the hub's signature of the rollout's notice does not check"
        );
        log!("hub: the hub stages Shoal {}", release.version);
        self.member.noticed(Notice {
            version: release.version,
            schema: release.schema,
        });
        Ok(())
    }

    /// As a machine: let go of the rollout to `version`, which the hub
    /// ended without a switch.
    pub(crate) fn hear_stage_cancelled(&self, version: &str) {
        if self.member.unnoticed(version) {
            log!("hub: the hub stopped rolling out Shoal {version}");
            self.discard_staged();
        }
    }

    /// As a machine: stage each release the hub's notices name, one at a
    /// time, and report where this machine stands.
    pub(crate) async fn keep_staging(&self, daemon: &dyn Daemon) {
        loop {
            self.member.staging_wake().notified().await;
            if let Some(notice) = self.member.stage_notice() {
                self.stage_noticed(daemon, notice).await;
            }
        }
    }

    /// Stage the release `notice` names and report it, while the notice
    /// stands. A machine Homebrew installed reports the upgrade the user is
    /// to run, then the release once Homebrew installed it.
    async fn stage_noticed(&self, daemon: &dyn Daemon, notice: Notice) {
        let still = || self.member.stage_notice().as_ref() == Some(&notice);
        let state = self.store.state_version();
        let staging = match reads_state(notice.schema, state) {
            false => Staging::Not(Stage::CantRead { state }),
            true => {
                let _turn = self.rollouts.kept_release.lock().await;
                self.stage_here(&notice.version, self.way(daemon)).await
            }
        };
        let mut stage = reported(staging, state);
        if stage == Stage::Upgrade {
            self.report_stage(&notice.version, Stage::Upgrade, still)
                .await;
            let message = format!(
                "The hub rolls Shoal {} out to the network, and Homebrew installed Shoal here: run {HOMEBREW_UPGRADE}; this machine switches with the hub",
                notice.version
            );
            self.notify(daemon, About::named(None), AlertKind::Rollout, message)
                .await;
            match crate::rollouts::upgraded(&notice.version, still).await {
                Some(staging) => stage = reported(staging, state),
                None => return,
            }
        }
        self.report_stage(&notice.version, stage, still).await;
    }

    /// Tell the hub that this machine's `stage` of `version`, while `still`
    /// holds.
    async fn report_stage(&self, version: &str, stage: Stage, still: impl Fn() -> bool) {
        if !still() {
            return;
        }
        let reported = async {
            let calls = (self.member.calls()).context("the link to the hub is down")?;
            let call = Call::Staged {
                version: version.to_owned(),
                stage,
            };
            match calls.call(call).await? {
                Reply::Delivered => Ok(()),
                reply => bail!("the hub answered with an unexpected {reply:?}"),
            }
        };
        let reported: Result<()> = reported.await;
        if let Err(error) = reported {
            log!("hub: could not report the stage of Shoal {version}: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests;
