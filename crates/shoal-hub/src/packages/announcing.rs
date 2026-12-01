//! A machine's announcement to the hub that it goes dark, as it sleeps or
//! shuts down, with the packages of the spaces that changed.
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

use super::sending::{self, packageable};
use crate::{Hub, daemon::Daemon, log, membership, session::Calls, time::UnixTime};

impl Hub {
    /// Tell the hub this machine goes to sleep and send it the packages of
    /// the spaces that changed, by `deadline`, keeping the link closed
    /// from [`Self::slept`] until [`Self::woke`]; on the hub's own machine
    /// and on one in no hub, do nothing more.
    pub async fn announce_sleep(&self, daemon: &dyn Daemon, deadline: Instant) {
        self.member.sleeps(true);
        self.change_risk(|causes| causes.going = true);
        let none = HashSet::new();
        (self.announce_going_dark(daemon, deadline, (&none, &none))).await;
    }

    /// Tell the hub this machine shuts down and send it, by `deadline`, the
    /// final packages of the spaces that changed but those `gone`, which a
    /// hand-over sends or sent. The `busy` spaces had something to do
    /// before the stop, which left their agents stopped. The hub waits for
    /// the machine to come back before it takes them over. The hub's own
    /// machine and one in no hub do nothing.
    pub async fn announce_shutdown(
        &self,
        daemon: &dyn Daemon,
        deadline: Instant,
        (gone, busy): (&HashSet<SpaceId>, &HashSet<SpaceId>),
    ) {
        self.change_risk(|causes| causes.going = true);
        self.announce_going_dark(daemon, deadline, (gone, busy))
            .await;
    }

    /// Tell the hub this machine goes dark and send it the packages of the
    /// spaces that changed but those `gone` by `deadline`, counting the
    /// `busy` ones among those with work, on a machine joined to a hub other
    /// than the hub's own.
    async fn announce_going_dark(
        &self,
        daemon: &dyn Daemon,
        deadline: Instant,
        (gone, busy): (&HashSet<SpaceId>, &HashSet<SpaceId>),
    ) {
        let joined = matches!(self.store.read(membership::load).await, Ok(Some(_)));
        if !self.is_hub(daemon)
            && joined
            && let Some(calls) = self.member.calls()
        {
            let announced = self.send_going_dark(daemon, &calls, (gone, busy));
            if tokio::time::timeout_at(deadline, announced).await.is_err() {
                log!(
                    "hub: the packages of this machine's spaces did not all reach the hub before it went dark"
                );
            }
        }
    }

    /// Close the link once the machine told the hub all it does before
    /// it sleeps, which stays closed until [`Self::woke`].
    pub fn slept(&self) {
        self.member.reread();
    }

    /// Open the link again once the machine fully woke, which tells the
    /// hub it is back, and it is no longer at risk.
    pub fn woke(&self) {
        self.change_risk(|causes| causes.going = false);
        self.member.sleeps(false);
        self.member.reread();
    }

    /// Send the hub over `calls` the notice that this machine goes dark,
    /// then the packages of its spaces but those `gone` that changed,
    /// counting the `busy` ones among those with work.
    async fn send_going_dark(
        &self,
        daemon: &dyn Daemon,
        calls: &Calls,
        (gone, busy): (&HashSet<SpaceId>, &HashSet<SpaceId>),
    ) {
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
        let spaces = (spaces.into_iter())
            .filter(|space| !went(space, gone))
            .collect();
        (self.send_current_packages(daemon, calls, spaces, !intermittent)).await;
    }

    /// Send the hub over `calls` the notice that this machine goes dark,
    /// returning the spaces whose packages to send: on an `intermittent`
    /// machine, which keeps the hub's packages current, every space a
    /// package can hold, and on any other, which keeps none, only those
    /// with work or among the `busy` ones.
    async fn send_dark_notice(
        &self,
        daemon: &dyn Daemon,
        calls: &Calls,
        (intermittent, busy): (bool, &HashSet<SpaceId>),
    ) -> Result<Vec<Space>> {
        // Before the hub returns this machine's claims.
        self.settle_claims_before_dark(daemon).await;
        let spaces = daemon.spaces().listed_spaces(Caller::user()).await?;
        // The hub returns the pooled starts to its pool instead.
        let pooled = self.pooled_here(daemon).await;
        let spaces: Vec<Space> = (spaces.into_iter())
            .filter(|space| packageable(space) && !pooled.contains(&space.id))
            .collect();
        let unsent = match intermittent {
            true => Some(self.store.read(sending::unsent).await?),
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

/// How far the packages of the spaces `ids` lag. On a machine that keeps
/// them current, each space with changes since `unsent` lags from then. On
/// any other, every space lags by an unknown time, so the hub trusts no
/// package it kept before.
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

/// Whether `space` went with a hand-over that sent the spaces `gone`: one
/// of them, or a chat in the worktree of one, which follows it.
fn went(space: &Space, gone: &HashSet<SpaceId>) -> bool {
    gone.contains(&space.id) || space.within().is_some_and(|within| gone.contains(within))
}

/// Those of `spaces` with work, as [`has_work`] reads it with the `busy`
/// ones, with the workspaces and chats that go with them.
async fn with_work(
    daemon: &dyn Daemon,
    spaces: Vec<Space>,
    busy: &HashSet<SpaceId>,
) -> Result<Vec<Space>> {
    let queued: HashSet<SpaceId> = (daemon.queue_view().visible_queue().await?.into_iter())
        .filter_map(|entry| entry.space_id)
        .collect();
    let working = (spaces.iter())
        .filter(|space| has_work(space, &queued, busy))
        .map(|space| space.id.clone())
        .collect();
    let going = together(&spaces, working);
    Ok(spaces
        .into_iter()
        .filter(|space| going.contains(&space.id))
        .collect())
}

/// The spaces `working` with the workspaces and chats among `spaces` that
/// go with them: a chat in a workspace's worktree goes only with that
/// workspace, which takes its chats along.
fn together(spaces: &[Space], mut working: HashSet<SpaceId>) -> HashSet<SpaceId> {
    let workspaces: Vec<SpaceId> = (spaces.iter())
        .filter(|space| working.contains(&space.id))
        .filter_map(|space| space.within().cloned())
        .collect();
    working.extend(workspaces);
    let chats: Vec<SpaceId> = (spaces.iter())
        .filter(|space| {
            space
                .within()
                .is_some_and(|within| working.contains(within))
        })
        .map(|space| space.id.clone())
        .collect();
    working.extend(chats);
    working
}

/// Whether `space` has work: an agent working, one `queued`, or work it had
/// before a stop, as `busy` names, whose restore may not be queued yet.
fn has_work(space: &Space, queued: &HashSet<SpaceId>, busy: &HashSet<SpaceId>) -> bool {
    let state = space.agent_state.as_ref().map(|status| status.state);
    state == Some(AgentState::Working) || queued.contains(&space.id) || busy.contains(&space.id)
}

#[cfg(test)]
mod tests;
