//! Each side's notice over its links that its daemon restarts now, which
//! keeps the link's end from counting as going dark.
use std::{sync::Arc, time::Duration};

use anyhow::{Result, bail};
use futures_util::future::join_all;
use shoal_ids::member_ids::MemberId;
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
    /// the hub, each machine whose link is open, after the switch to the
    /// release the hub restarts onto for those that staged it, and as a
    /// machine joined to a hub, the hub. Waits at most [`NOTICE_WITHIN`].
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

    /// The links that hear this daemon's restart, with the machine of
    /// each: as the hub, those of the machines, and as a machine joined to
    /// a hub, its link to the hub.
    fn restart_recipients(&self, daemon: &dyn Daemon) -> Vec<(Option<MemberId>, Arc<Calls>)> {
        if !self.is_hub(daemon) {
            return (self.member.calls().into_iter())
                .map(|calls| (None, calls))
                .collect();
        }
        let state = self.store.state();
        (self.links.connected().into_iter())
            .filter(|id| {
                record::get(&state, id).is_some_and(|member| member.kind == MemberKind::Machine)
            })
            .filter_map(|id| Some((Some(id.clone()), self.links.calls(&id)?)))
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

/// Tell the other side of `calls` that this daemon restarts now, after
/// the `switch` to the release it restarts onto, if any.
async fn tell_restarting(calls: &Arc<Calls>, switch: Option<String>) {
    if let Some(version) = switch {
        tell(calls, Call::Switch { version }).await;
    }
    tell(calls, Call::Restarting).await;
}

/// Send `call`, a notice of this daemon's restart, over `calls`.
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
