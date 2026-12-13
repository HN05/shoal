use shoal_daemon_base::callers::Caller;
use std::{collections::HashSet, sync::Arc};

use anyhow::Result;
use futures_util::future::join_all;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    hub::{
        link::{Call, Reply},
        packages::{Destination, Handed, Handing, Leaving},
    },
    model::Space,
};
use tokio::time::Instant;

use super::sending::packages_hold;
use crate::{
    Hub,
    daemon::Daemon,
    log, membership,
    session::{Calls, Unanswered},
    time::UnixTime,
};
use decide::Event;

pub(crate) mod decide;
mod delivering;
mod leaving;
mod own;
pub(crate) mod records;
mod resuming;
mod settling;

pub(crate) use records::HandingOver;
#[cfg(test)]
pub(crate) use records::samples as handing_samples;

enum Route {
    Link(Arc<Calls>),
    Own(MemberId),
}

const IN_NO_NETWORK: &str = "this machine is in no network";

impl Hub {
    /// The hub's own machine keeps running to place the spaces, so it hands
    /// them over only once its user paused it.
    pub async fn hands_over(&self, daemon: &dyn Daemon, leaving: Leaving) -> bool {
        if self.is_hub(daemon) {
            return leaving == Leaving::Paused;
        }
        membership::load(&self.store.state()).is_some()
    }

    pub async fn hand_over(
        &self,
        daemon: &dyn Daemon,
        deadline: Instant,
        (handing, kept): (&Handing, &HashSet<SpaceId>),
        leaving: Leaving,
    ) -> Option<Vec<(Space, Handed)>> {
        let hands_over = self.hands_over(daemon, leaving).await;
        if !hands_over && leaving == Leaving::Away {
            return None;
        }
        let spaces = match daemon.spaces().listed_spaces(Caller::root()).await {
            Ok(spaces) => spaces,
            Err(error) => {
                log!("hub: could not list the spaces to hand over: {error:#}");
                return Some(Vec::new());
            }
        };
        let recording = self.recording_here().await;
        let went = self.went_spaces().await;
        let spaces: Vec<Space> = (spaces.into_iter())
            .filter(|space| {
                packages_hold(space, &recording)
                    && handing.takes(space)
                    && !kept.contains(&space.id)
                    && !went.contains(&space.id)
            })
            .collect();
        let route = match hands_over {
            true => self.begin_handing(daemon, &spaces).await,
            false => Err(IN_NO_NETWORK.to_owned()),
        };
        let route = match route {
            Ok(route) => route,
            Err(why) => {
                return Some(
                    (spaces.into_iter())
                        .map(|space| (space, Handed::Stayed(why.clone())))
                        .collect(),
                );
            }
        };
        Some(self.hand_over_all(daemon, &route, spaces, deadline).await)
    }

    async fn begin_handing(
        &self,
        daemon: &dyn Daemon,
        spaces: &[Space],
    ) -> std::result::Result<Route, String> {
        let route = (self.route(daemon).await).map_err(|error| format!("{error:#}"))?;
        let (ids, at): (Vec<SpaceId>, _) = (
            spaces.iter().map(|space| space.id.clone()).collect(),
            UnixTime::now(),
        );
        let begun = self.store.write(move |tx| {
            for id in &ids {
                records::change(tx, id, Event::Begin { at })?;
            }
            Ok(())
        });
        begun
            .await
            .map_err(|error| format!("this machine could not record its hand-over: {error:#}"))?;
        Ok(route)
    }

    async fn route(&self, daemon: &dyn Daemon) -> Result<Route> {
        match self.is_hub(daemon) {
            true => Ok(Route::Own(self.own_member().await?)),
            false => Ok(Route::Link(self.hub_calls().await?)),
        }
    }

    async fn hand_over_all(
        &self,
        daemon: &dyn Daemon,
        route: &Route,
        spaces: Vec<Space>,
        deadline: Instant,
    ) -> Vec<(Space, Handed)> {
        let handing = spaces.into_iter().map(|space| async move {
            let handed = self.hand_over_by(daemon, route, &space, deadline).await;
            (space, handed)
        });
        join_all(handing).await
    }

    /// Once this machine read where the hub sends it, this machine
    /// leaves it there, and whether the hub took that word decides only
    /// whether the space surely went.
    async fn hand_over_by(
        &self,
        daemon: &dyn Daemon,
        route: &Route,
        space: &Space,
        deadline: Instant,
    ) -> Handed {
        let placed = self.placed_by(daemon, route, space, deadline);
        let placement = match placed.await {
            Ok(placement) => placement,
            Err(why) => return self.stays(&space.id, why).await,
        };
        let releasing = match self.leave_space(daemon, &space.id).await {
            Ok(releasing) => releasing,
            Err(why) => return self.stays(&space.id, why).await,
        };
        let releasing_as = (&space.id, placement.handover);
        let released = self.release(route, releasing_as, deadline).await;
        if !matches!(released, Some(Ok(Reply::Delivered))) {
            log!(
                "hub: the hub did not take space {} as released: {released:?}",
                space.name
            );
        }
        let handed = released_as(released, placement.destination);
        match &handed {
            Handed::Went(_) => self.record_handing(&space.id, Event::Confirmed).await,
            Handed::Stayed(_) => self.stays_after_leaving(daemon, &space.id).await,
            Handed::Unconfirmed(_) => {}
        }
        leaving::end_release(releasing, &space.id).await;
        handed
    }

    pub async fn stay(&self, daemon: &dyn Daemon) {
        self.change_risk(|causes| causes.going = false);
        self.forget_handed_over().await;
        if self.is_hub(daemon) {
            return self.stay_own(daemon).await;
        }
        if !self.hands_over(daemon, Leaving::Away).await {
            return;
        }
        // While the link is down, the hub has it retire them once it opens,
        // and it asks about its unconfirmed releases then.
        if let Err(error) = self.through_hub(Call::Stay).await {
            return log!("hub: could not tell the hub this machine stays: {error:#}");
        }
        let ask = async |call| self.through_hub(call).await;
        self.settle_unconfirmed(daemon, ask).await;
    }
}

/// The hub continues the space once it took
/// the release, and may have when its answer never came. It surely did not
/// when it refused the release or the release never left this machine.
fn released_as(released: Option<Result<Reply>>, destination: Destination) -> Handed {
    match released {
        Some(Ok(Reply::Delivered)) => Handed::Went(destination),
        None => Handed::Unconfirmed(destination),
        Some(Err(error)) if error.is::<Unanswered>() => Handed::Unconfirmed(destination),
        Some(Err(error)) => Handed::Stayed(format!("the hub refused it: {error:#}")),
        Some(Ok(reply)) => Handed::Stayed(format!("the hub answered with {reply:?}")),
    }
}

#[cfg(test)]
mod tests;
