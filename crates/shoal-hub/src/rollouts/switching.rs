use shoal_daemon_base::notifications::About;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::alerts::AlertKind;

use super::{decide, record, record::HubRollout};
use crate::{Hub, daemon::Daemon, log};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Switching {
    pub version: String,
    pub members: Vec<MemberId>,
}

impl Hub {
    pub(super) async fn switch(&self, daemon: &dyn Daemon) {
        let Some(version) =
            (record::get(&self.store.state())).map(|rollout| rollout.target.clone())
        else {
            return;
        };
        log!("hub: the stage of Shoal {version} ended; switching to it");
        // A stage of a newer request keeps its release where this one's is.
        let _turn = self.rollouts.kept_release.lock().await;
        match self.install_kept(&version).await {
            Ok(()) => {
                *self.rollouts.installed.lock().unwrap() = Some(version.clone());
                if !self.member.restarts() {
                    let message = format!(
                        "The hub switches to Shoal {version}, but its daemon runs in the foreground: restart it"
                    );
                    log!("hub: {message}");
                    self.notify(daemon, About::named(None), AlertKind::Rollout, message)
                        .await;
                }
            }
            Err(error) => self.switch_failed(version, &error).await,
        }
    }

    async fn switch_failed(&self, version: String, error: &anyhow::Error) {
        let error = crate::shown(&format!("could not install it: {error:#}"));
        let failed =
            move |current: Option<&HubRollout>| decide::switch_failed(current, &version, error);
        if let Err(error) = self.decide_rollout(failed).await {
            log!("hub: could not record its failed switch: {error:#}");
        }
    }

    pub(crate) async fn machines_to_switch(&self) -> Option<Switching> {
        let installed = self.rollouts.installed.lock().unwrap().clone()?;
        let connected = self.linked_machines();
        let members = decide::switching(record::get(&self.store.state()), &installed, &connected);
        if let Err(error) = self.hear_switching(&members).await {
            log!("hub: could not count the switching machines' restarts as planned: {error:#}");
        }
        Some(Switching {
            version: installed,
            members,
        })
    }
}
