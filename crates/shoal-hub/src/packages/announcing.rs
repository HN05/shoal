use shoal_daemon_base::callers::Caller;
use std::collections::{HashMap, HashSet};

use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::{
        availability::Availability,
        dark::Lagging,
        link::{Call, Reply},
    },
    model::Space,
    state::AgentState,
};
use tokio::time::Instant;

use super::sending::{self, packages_hold};
use crate::{Hub, daemon::Daemon, log, membership, session::Calls, time::UnixTime};

impl Hub {
    pub async fn announce_sleep(&self, daemon: &dyn Daemon, deadline: Instant) {
        self.member.sleeps(true);
        self.change_risk(|causes| causes.going = true);
        (self.announce_going_dark(daemon, deadline, &HashSet::new())).await;
    }

    pub async fn announce_shutdown(
        &self,
        daemon: &dyn Daemon,
        deadline: Instant,
        busy: &HashSet<SpaceId>,
    ) {
        self.change_risk(|causes| causes.going = true);
        self.announce_going_dark(daemon, deadline, busy).await;
    }

    async fn announce_going_dark(
        &self,
        daemon: &dyn Daemon,
        deadline: Instant,
        busy: &HashSet<SpaceId>,
    ) {
        let joined = membership::load(&self.store.state()).is_some();
        if !self.is_hub(daemon)
            && joined
            && let Some(calls) = self.member.calls()
        {
            let announced = async {
                // Before the link closes, so other machines claim them.
                if let Err(error) = self.give_back_jobs(daemon).await {
                    log!("hub: could not give back the jobs this machine claimed: {error:#}");
                }
                self.send_going_dark(daemon, &calls, busy).await;
            };
            if tokio::time::timeout_at(deadline, announced).await.is_err() {
                log!(
                    "hub: the packages of this machine's spaces did not all reach the hub before it went dark"
                );
            }
        }
    }

    pub fn slept(&self) {
        self.member.reread();
    }

    pub fn woke(&self) {
        self.change_risk(|causes| causes.going = false);
        self.member.sleeps(false);
        self.member.reread();
    }

    async fn send_going_dark(&self, daemon: &dyn Daemon, calls: &Calls, busy: &HashSet<SpaceId>) {
        let intermittent = self.member.has_availability(Availability::Intermittent);
        // The packages it compares with may be gone from the hub since the
        // packaging loop last asked.
        if intermittent {
            self.forget_packages_the_hub_lacks(calls).await;
        }
        let noticed = self.send_dark_notice(daemon, calls, (intermittent, busy));
        let spaces = match noticed.await {
            Ok(spaces) => spaces,
            Err(error) => {
                return log!("hub: could not tell the hub this machine goes dark: {error:#}");
            }
        };
        let gone = self.handed_spaces().await;
        let spaces = (spaces.into_iter())
            .filter(|space| !gone.contains(&space.id))
            .collect();
        (self.send_current_packages(daemon, calls, spaces, !intermittent)).await;
    }

    async fn send_dark_notice(
        &self,
        daemon: &dyn Daemon,
        calls: &Calls,
        (intermittent, busy): (bool, &HashSet<SpaceId>),
    ) -> Result<Vec<Space>> {
        let spaces = daemon.spaces().listed_spaces(Caller::root()).await?;
        let recording = self.recording_here().await;
        let spaces: Vec<Space> = (spaces.into_iter())
            .filter(|space| packages_hold(space, &recording))
            .collect();
        let unsent = match intermittent {
            true => Some(sending::unsent(&self.store.state())?),
            false => None,
        };
        let lagging = lags(spaces.iter().map(|space| &space.id), unsent.as_ref());
        let sending = match intermittent {
            true => spaces,
            false => with_work(daemon, spaces, busy).await?,
        };
        let notice = Call::GoingDark {
            lagging,
            busy: busy.iter().cloned().collect(),
            sent_at: UnixTime::now(),
        };
        match calls.call(notice).await? {
            Reply::Delivered => Ok(sending),
            reply => bail!("the hub answered with an unexpected {reply:?}"),
        }
    }
}

/// On a machine that keeps no packages current, every space lags by an
/// unknown time, so the hub trusts no package it kept before.
fn lags<'a>(
    ids: impl Iterator<Item = &'a SpaceId>,
    unsent: Option<&HashMap<SpaceId, UnixTime>>,
) -> Vec<Lagging> {
    ids.filter_map(|id| {
        let since = match unsent {
            Some(unsent) => Some(*unsent.get(id)?),
            None => None,
        };
        Some(Lagging {
            space: id.clone(),
            since,
        })
    })
    .collect()
}

async fn with_work(
    daemon: &dyn Daemon,
    spaces: Vec<Space>,
    busy: &HashSet<SpaceId>,
) -> Result<Vec<Space>> {
    let queued: HashSet<SpaceId> = (daemon.queue_view().visible_queue().await?.into_iter())
        .filter_map(|entry| entry.space_id)
        .collect();
    Ok(spaces
        .into_iter()
        .filter(|space| has_work(space, &queued, busy))
        .collect())
}

/// A space in `busy` had work before a stop whose restore may not be queued
/// yet.
fn has_work(space: &Space, queued: &HashSet<SpaceId>, busy: &HashSet<SpaceId>) -> bool {
    let turn = space.space_state.agent.turn();
    turn == Some(AgentState::Working) || queued.contains(&space.id) || busy.contains(&space.id)
}

#[cfg(test)]
mod tests;
