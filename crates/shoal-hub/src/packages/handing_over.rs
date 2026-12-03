//! A machine's side of its hand-over as its user walks away or pauses it,
//! or as it sleeps once they walked away.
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

use super::sending::packageable;
use crate::{
    Hub,
    daemon::Daemon,
    log, membership,
    session::{Calls, Unanswered},
    time::UnixTime,
};

mod own;
pub(crate) use own::OwnReleases;

/// Where this machine sends the spaces it hands over.
enum Route {
    /// Over its link, to the hub it joined.
    Link(Arc<Calls>),
    /// To the hub this daemon is, as the hub's own machine `MemberId`.
    Own(MemberId),
}

/// Why a machine in no hub keeps the spaces a pause would hand over.
const IN_NO_HUB: &str = "this machine is in no hub";

impl Hub {
    /// Whether this machine hands its spaces over as it is `leaving`: one
    /// joined to a hub, and the hub's own, which keeps running to place
    /// them, only once its user paused it.
    pub async fn hands_over(&self, daemon: &dyn Daemon, leaving: Leaving) -> bool {
        if self.is_hub(daemon) {
            return leaving == Leaving::Paused;
        }
        matches!(self.store.read(membership::load).await, Ok(Some(_)))
    }

    /// Hand each of this machine's spaces `handing` takes but those `kept`
    /// here over through the hub by `deadline` as it is `leaving`, and
    /// where each went; none on a machine that [hands nothing
    /// over](Self::hands_over) then, but for a pause the spaces it takes,
    /// which stay in a machine in no hub.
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
        // The pool, not a hand-over, places a start that waits for a claim
        // or prepares one.
        let pooled = self.pooled_here(daemon).await;
        let spaces = (spaces.into_iter()).filter(|space| {
            packageable(space)
                && handing.takes(space)
                && !kept.contains(&space.id)
                && !pooled.contains(&space.id)
        });
        let route = match hands_over {
            true => self
                .route(daemon)
                .await
                .map_err(|error| format!("{error:#}")),
            false => Err(IN_NO_HUB.to_owned()),
        };
        let route = match route {
            Ok(route) => route,
            Err(why) => {
                return Some(
                    spaces
                        .map(|space| (space, Handed::Stayed(why.clone())))
                        .collect(),
                );
            }
        };
        // A chat in a workspace's worktree follows that workspace.
        let (chats, others): (Vec<Space>, Vec<Space>) =
            spaces.partition(|space| space.within().is_some());
        let none = HashSet::new();
        let mut handed = (self.hand_over_all(daemon, &route, others, (deadline, &none))).await;
        let left: HashSet<SpaceId> = (handed.iter())
            .filter(|(_, handed)| handed.left())
            .map(|(space, _)| space.id.clone())
            .collect();
        handed.extend((self.hand_over_all(daemon, &route, chats, (deadline, &left))).await);
        Some(handed)
    }

    /// Where this machine sends the spaces it hands over: the hub its daemon
    /// is, or else the one it joined, failing while its link is down.
    async fn route(&self, daemon: &dyn Daemon) -> Result<Route> {
        match self.is_hub(daemon) {
            true => Ok(Route::Own(self.own_member().await?)),
            false => Ok(Route::Link(self.hub_calls().await?)),
        }
    }

    /// Hand each of `spaces` over through the hub on `route` by `deadline`, all
    /// at once, and return where each went. A chat in a workspace's worktree
    /// goes only once this machine `left` that workspace to the hub.
    async fn hand_over_all(
        &self,
        daemon: &dyn Daemon,
        route: &Route,
        spaces: Vec<Space>,
        (deadline, left): (Instant, &HashSet<SpaceId>),
    ) -> Vec<(Space, Handed)> {
        let handing = spaces.into_iter().map(|space| async move {
            let handed = match space.within() {
                Some(workspace) if !left.contains(workspace) => {
                    let why = "the workspace whose worktree it runs in stays here";
                    Handed::Stayed(why.into())
                }
                within => (self.hand_over_by(daemon, route, (&space, within), deadline)).await,
            };
            (space, handed)
        });
        join_all(handing).await
    }

    /// Hand `space` over through the hub on `route` by `deadline`, and
    /// where it went: once it read where the hub sends it, this machine
    /// leaves it there, and whether the hub took that word decides only
    /// whether the space surely went.
    async fn hand_over_by(
        &self,
        daemon: &dyn Daemon,
        route: &Route,
        (space, within): (&Space, Option<&SpaceId>),
        deadline: Instant,
    ) -> Handed {
        let handing = self.send_final_package(daemon, route, (space, within));
        let destination = match tokio::time::timeout_at(deadline, handing).await {
            Ok(Ok(Some(destination))) => destination,
            Ok(Ok(None)) => {
                return Handed::Stayed("the hub has no start to place it by".into());
            }
            Ok(Err(error)) => {
                log!("hub: could not hand space {} over: {error:#}", space.name);
                return Handed::Stayed(format!("{error:#}"));
            }
            Err(_) => {
                let why = "its package did not reach the hub in time";
                return Handed::Stayed(why.into());
            }
        };
        let released = self.release(route, &space.id, deadline).await;
        if !matches!(released, Some(Ok(Reply::Delivered))) {
            log!(
                "hub: the hub did not take space {} as released: {released:?}",
                space.name
            );
        }
        released_as(released, destination)
    }

    /// Send the hub on `route` the final package of `space`, and return where
    /// the hub sends it, none when no machine can take it. `within` names the
    /// workspace a chat runs in.
    async fn send_final_package(
        &self,
        daemon: &dyn Daemon,
        route: &Route,
        (space, within): (&Space, Option<&SpaceId>),
    ) -> Result<Option<Destination>> {
        match route {
            Route::Link(calls) => self.hand_over_space(daemon, calls, (space, within)).await,
            Route::Own(own) => self.hand_over_own(daemon, own, (space, within)).await,
        }
    }

    /// Tell the hub on `route` that this machine leaves the space `id`
    /// where the hub sends it, and the hub's answer, none when it did not
    /// come by `deadline`.
    async fn release(
        &self,
        route: &Route,
        id: &SpaceId,
        deadline: Instant,
    ) -> Option<Result<Reply>> {
        match route {
            Route::Link(calls) => {
                let release = calls.call(Call::Release { space: id.clone() });
                tokio::time::timeout_at(deadline, release).await.ok()
            }
            Route::Own(own) => Some(self.release_own(own, id).map(|()| Reply::Delivered)),
        }
    }

    /// Tell the hub this machine stays after all, as once its shutdown was
    /// cancelled or its user came back or unpaused it. It is no longer at
    /// risk for a shutdown. The hub then has it retire the spaces other
    /// machines took over. As the hub, retire them here. A machine in no
    /// hub does nothing more.
    pub async fn stay(&self, daemon: &dyn Daemon) {
        self.change_risk(|causes| causes.going = false);
        if self.is_hub(daemon) {
            return self.stay_own(daemon).await;
        }
        if !self.hands_over(daemon, Leaving::Away).await {
            return;
        }
        // While the link is down, the hub has it retire them once it opens.
        if let Err(error) = self.through_hub(Call::Stay).await {
            log!("hub: could not tell the hub this machine stays: {error:#}");
        }
    }

    /// Send the hub the final package of `space` over a stream of
    /// `calls`, and where the hub sends the space, none where no machine
    /// can take it.
    async fn hand_over_space(
        &self,
        daemon: &dyn Daemon,
        calls: &Calls,
        (space, within): (&Space, Option<&SpaceId>),
    ) -> Result<Option<Destination>> {
        // Taken before the package, so a copy that changes after it differs.
        let state = daemon.packages().package_state(space).await?;
        let delivered = self.deliver_final_package(daemon, calls, (space, within));
        // A regular upload the walk-away's risk woke goes first, so the final
        // package arrives last. The hub keeps it whole, which a takeover goes
        // by.
        self.upload(&space.id, &state, delivered).await
    }

    /// Build the final package of `space` and write it up a stream of
    /// `calls`, returning where the hub sends the space once it kept it.
    async fn deliver_final_package(
        &self,
        daemon: &dyn Daemon,
        calls: &Calls,
        (space, within): (&Space, Option<&SpaceId>),
    ) -> Result<Option<Destination>> {
        let directory = tempfile::tempdir()?;
        let file = directory.path().join("package.shoal");
        let built_at = UnixTime::now();
        let packaged = daemon.packages().write_package(space, &file).await?;
        let start = daemon.packages().package_start(space, &packaged).await?;
        let hand_over = |stream| Call::HandOver {
            space: space.id.clone(),
            built_at,
            stream,
            start,
            within: within.cloned(),
        };
        let (mut answer, mut package) = calls.duplex(hand_over).await?;
        package.write_file(&file).await?;
        package.end(None).await;
        let mut written = Vec::new();
        while let Some(bytes) = answer.next().await? {
            written.extend(bytes);
        }
        Ok(serde_json::from_slice(&written)?)
    }
}

/// Where a space this machine released to the hub went, as the hub's
/// answer says, with `destination` as the hub sent it. Returns none when the
/// answer did not come in time. The hub continues the space once it took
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
