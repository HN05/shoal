use std::{sync::Arc, time::Duration};

use anyhow::{Result, bail};
use futures_util::future::join_all;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::link::{Call, Reply};

use crate::{
    Hub, daemon::Daemon, log, members::record, membership, session::Calls, time::UnixTime,
};

/// Bounded so a side that
/// does not answer never holds the restart back.
const NOTICE_WITHIN: Duration = Duration::from_secs(5);

impl Hub {
    pub async fn announce_restart(&self, daemon: &dyn Daemon) {
        let switching = match self.is_hub(daemon) {
            true => self.machines_to_switch().await,
            false => None,
        };
        let recipients = self.restart_recipients(daemon);
        let told = join_all(recipients.iter().map(|(member, calls)| {
            let switch = (switching.as_ref())
                .filter(|switching| {
                    member
                        .as_ref()
                        .is_some_and(|m| switching.members.contains(m))
                })
                .map(|switching| switching.version.clone());
            tell_restarting(calls, switch)
        }));
        if tokio::time::timeout(NOTICE_WITHIN, told).await.is_err() {
            log!("hub: the notice that this daemon restarts did not reach every link in time");
        }
    }

    fn restart_recipients(&self, daemon: &dyn Daemon) -> Vec<(Option<MemberId>, Arc<Calls>)> {
        if !self.is_hub(daemon) {
            return (self.member.calls().into_iter())
                .map(|calls| (None, calls))
                .collect();
        }
        let state = self.store.state();
        (self.links.connected().into_iter())
            .filter(|id| record::get(&state, id).is_some())
            .filter_map(|id| Some((Some(id.clone()), self.links.calls(&id)?)))
            .collect()
    }

    pub(crate) async fn hear_hub_restarting(&self) -> Result<()> {
        let since = UnixTime::now();
        (self.store)
            .write(move |tx| membership::hub_restarts(tx, since))
            .await
    }
}

async fn tell_restarting(calls: &Arc<Calls>, switch: Option<String>) {
    if let Some(version) = switch {
        tell(calls, Call::Switch { version }).await;
    }
    tell(calls, Call::Restarting).await;
}

async fn tell(calls: &Arc<Calls>, call: Call) {
    let told = async {
        match calls.call(call).await? {
            Reply::Delivered => Ok(()),
            reply => bail!("the other side answered with an unexpected {reply:?}"),
        }
    };
    let told: Result<()> = told.await;
    if let Err(error) = told {
        log!("hub: could not announce this daemon's restart: {error:#}");
    }
}
