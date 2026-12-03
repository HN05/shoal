//! The hub's own machine handing its spaces over once its user paused it.
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, Result, anyhow};
use shoal_core::fsutil::off_runtime;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{hub::packages::Destination, model::Space};
use tokio::sync::mpsc;

use super::super::{Continuation, Sent, handovers::Released};
use crate::{Hub, daemon::Daemon, log, time::UnixTime};

/// A space the hub's own machine left to the hub: that machine, the
/// space, and where it goes.
type OwnRelease = (MemberId, SpaceId, Released);

/// The spaces the hub's own machine left to the hub, which its background
/// continues where the hub placed them.
pub(crate) struct OwnReleases {
    sender: mpsc::UnboundedSender<OwnRelease>,
    receiver: Mutex<Option<mpsc::UnboundedReceiver<OwnRelease>>>,
}

impl Default for OwnReleases {
    fn default() -> Self {
        let (sender, receiver) = mpsc::unbounded_channel();
        Self {
            sender,
            receiver: Mutex::new(Some(receiver)),
        }
    }
}

impl Hub {
    /// As the paused hub's own machine `own`: keep the final package of
    /// `space`, and return where [`Self::destination`] sends the space. A chat
    /// in the workspace `within`'s worktree goes where that workspace went.
    pub(super) async fn hand_over_own(
        &self,
        daemon: &dyn Daemon,
        own: &MemberId,
        (space, within): (&Space, Option<&SpaceId>),
    ) -> Result<Option<Destination>> {
        self.ensure_package_room(daemon).await?;
        self.record_leaving(own, true).await?;
        let start = self.keep_own_package(daemon, own, (space, within)).await?;
        let destination = (self.destination(daemon, own, (within, Some(start.clone())))).await?;
        if let Some(destination) = &destination {
            let placed = (own, within, Some(start));
            (self.handovers).place(&space.id, placed, destination.clone());
        }
        Ok(destination)
    }

    /// Keep the package of `space`, which the hub's own machine `own` hands
    /// over after the workspace `within`, as the hub keeps a package a machine
    /// sends. Returns the start its agent would make.
    async fn keep_own_package(
        &self,
        daemon: &dyn Daemon,
        own: &MemberId,
        (space, within): (&Space, Option<&SpaceId>),
    ) -> Result<shoal_schedule::placement::snapshot::Request> {
        // Taken before the package, so a copy that changes after it differs.
        let state = daemon.packages().package_state(space).await?;
        let kept = self.build_own_package(daemon, own, (space, within));
        self.upload(&space.id, &state, kept).await
    }

    /// Build the package of `space`, which the hub's own machine `own`
    /// hands over after the workspace `within`, and keep it. Returns the
    /// start its agent would make.
    async fn build_own_package(
        &self,
        daemon: &dyn Daemon,
        own: &MemberId,
        (space, within): (&Space, Option<&SpaceId>),
    ) -> Result<shoal_schedule::placement::snapshot::Request> {
        let incoming = self.incoming_package_directory().await?;
        let file = incoming.path().join("package.shoal");
        let built_at = UnixTime::now();
        let packaged = daemon.packages().write_package(space, &file).await?;
        let start = daemon.packages().package_start(space, &packaged).await?;
        let size = file_size(&file).await?;
        let sent = Sent {
            member: own.clone(),
            space: space.id.clone(),
            built_at,
            arrived_at: built_at,
            continuation: Continuation {
                start: Some(start.clone()),
                within: within.cloned(),
            },
            handed_over: true,
        };
        let incoming_file = tempfile::TempPath::try_from_path(&file)?;
        self.place_package(sent, size, incoming_file).await?;
        Ok(start)
    }

    /// As the paused hub's own machine `own`: leave the space `id` where
    /// the hub placed it, for the hub's background to continue it there.
    pub(super) fn release_own(&self, own: &MemberId, id: &SpaceId) -> Result<()> {
        let released = self.handovers.release(id, (own, None))?;
        (self.own_releases.sender)
            .send((own.clone(), id.clone(), released))
            .map_err(|_| anyhow!("the hub no longer continues the spaces handed over"))
    }

    /// As the hub: continue each space its own machine leaves it where it
    /// placed the space, until the daemon stops.
    pub(crate) async fn keep_continuing_own(self: &Arc<Self>, daemon: &Arc<dyn Daemon>) {
        let Some(mut receiver) = self.own_releases.receiver.lock().unwrap().take() else {
            return;
        };
        while let Some((own, id, released)) = receiver.recv().await {
            tokio::spawn((self.clone()).continue_released(daemon.clone(), own, id, released));
        }
    }

    /// As the hub, whose own machine was paused and is no longer: stay, and
    /// retire the copies of the spaces taken over from it now.
    pub(super) async fn stay_own(&self, daemon: &dyn Daemon) {
        let own = match self.own_member().await {
            Ok(own) => own,
            Err(error) => return log!("hub: could not read its own machine to stay: {error:#}"),
        };
        if let Err(error) = self.record_leaving(&own, false).await {
            log!("hub: could not record that its own machine stays: {error:#}");
        }
        self.handovers.stays(&own);
        self.retire_own(daemon, &own).await;
    }
}

async fn file_size(path: &std::path::Path) -> Result<u64> {
    let path = path.to_owned();
    off_runtime::run(move || {
        let metadata = std::fs::metadata(&path);
        Ok(metadata
            .with_context(|| format!("read {}", path.display()))?
            .len())
    })
    .await
}

#[cfg(test)]
mod tests;
