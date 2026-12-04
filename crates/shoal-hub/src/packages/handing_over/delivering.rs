//! Sending the hub a space's final package as this machine hands it over,
//! reading where the hub places it, and telling the hub it leaves it there.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::{
        link::{Call, Reply},
        packages::Destination,
    },
    model::Space,
};
use tokio::time::Instant;

use super::Route;
use super::decide::Event;
use crate::{Hub, daemon::Daemon, log, session::Calls, time::UnixTime};

impl Hub {
    /// Where the hub sends `space`, once its final package reached the hub
    /// on `route` by `deadline`; why it stays when it did not.
    pub(super) async fn placed_by(
        &self,
        daemon: &dyn Daemon,
        route: &Route,
        (space, within): (&Space, Option<&SpaceId>),
        deadline: Instant,
    ) -> std::result::Result<Destination, String> {
        let handing = self.send_final_package(daemon, route, (space, within));
        match tokio::time::timeout_at(deadline, handing).await {
            Ok(Ok(Some(destination))) => Ok(destination),
            Ok(Ok(None)) => Err("the hub has no start to place it by".to_owned()),
            Ok(Err(error)) => {
                log!("hub: could not hand space {} over: {error:#}", space.name);
                Err(format!("{error:#}"))
            }
            Err(_) => Err("its package did not reach the hub in time".to_owned()),
        }
    }

    /// Send the hub on `route` the final package of `space`, and return where
    /// the hub sends it, none when no machine can take it. `within` names the
    /// workspace a chat runs in.
    pub(super) async fn send_final_package(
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
    pub(super) async fn release(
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
            Route::Own(own) => Some(self.release_own(own, id).await.map(|()| Reply::Delivered)),
        }
    }

    /// Send the hub the final package of `space` over a stream of
    /// `calls`, and where the hub sends the space, none where no machine
    /// can take it.
    pub(super) async fn hand_over_space(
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
    pub(super) async fn deliver_final_package(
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
        self.record_handing(&space.id, Event::Delivered).await;
        let mut written = Vec::new();
        while let Some(bytes) = answer.next().await? {
            written.extend(bytes);
        }
        Ok(serde_json::from_slice(&written)?)
    }
}
