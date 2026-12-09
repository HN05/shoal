//! Each side's notice over its links that its daemon restarts now, which
//! keeps the link's end from counting as going dark.
use std::{sync::Arc, time::Duration};

use anyhow::{Result, bail};
use futures_util::future::join_all;
use shoal_protocol::hub::{
    MemberKind,
    link::{Call, Reply},
};

use crate::{
    Hub, daemon::Daemon, log, members::record, membership, session::Calls, time::UnixTime,
};

/// How long a daemon that restarts waits for its notices, so a side that
/// does not answer never holds the restart back.
const NOTICE_WITHIN: Duration = Duration::from_secs(5);

impl Hub {
    /// Tell the other side of each link that this daemon restarts now: as
    /// the hub, each machine whose link is open, and as a machine joined to
    /// a hub, the hub. Waits at most [`NOTICE_WITHIN`].
    pub async fn announce_restart(&self, daemon: &dyn Daemon) {
        let recipients = self.restart_recipients(daemon);
        let told = join_all(recipients.iter().map(tell_restarting));
        if tokio::time::timeout(NOTICE_WITHIN, told).await.is_err() {
            log!("hub: the notice that this daemon restarts did not reach every link in time");
        }
    }

    /// The links that hear this daemon's restart: as the hub, those of the
    /// machines, and as a machine joined to a hub, its link to the hub.
    fn restart_recipients(&self, daemon: &dyn Daemon) -> Vec<Arc<Calls>> {
        if !self.is_hub(daemon) {
            return self.member.calls().into_iter().collect();
        }
        let state = self.store.state();
        (self.links.connected().into_iter())
            .filter(|id| {
                record::get(&state, id).is_some_and(|member| member.kind == MemberKind::Machine)
            })
            .filter_map(|id| self.links.calls(&id))
            .collect()
    }

    /// As a machine: record the hub's notice that it restarts now.
    pub(crate) async fn hear_hub_restarting(&self) -> Result<()> {
        let since = UnixTime::now();
        (self.store)
            .write(move |tx| membership::hub_restarts(tx, since))
            .await
    }
}

/// Tell the other side of `calls` that this daemon restarts now.
async fn tell_restarting(calls: &Arc<Calls>) {
    let told = async {
        match calls.call(Call::Restarting).await? {
            Reply::Delivered => Ok(()),
            reply => bail!("the other side answered with an unexpected {reply:?}"),
        }
    };
    let told: Result<()> = told.await;
    if let Err(error) = told {
        log!("hub: could not announce this daemon's restart: {error:#}");
    }
}
