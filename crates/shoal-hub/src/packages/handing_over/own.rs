//! The hub's own machine handing its spaces over once its user paused it.
use anyhow::{Context as _, Result};
use shoal_core::fsutil::off_runtime;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    hub::{
        link::{Call, Reply},
        packages::Destination,
    },
    model::Space,
};

use super::super::{Continuation, Sent};
use crate::{Hub, daemon::Daemon, log, time::UnixTime};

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
        self.record_handing(&space.id, super::decide::Event::Delivered)
            .await;
        let destination = (self.destination(daemon, own, (within, Some(start)))).await?;
        if let Some(destination) = &destination {
            (self.record_placed((own, &space.id), within, destination)).await?;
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
    pub(super) async fn release_own(&self, own: &MemberId, id: &SpaceId) -> Result<()> {
        self.hear_release(own, id).await
    }

    /// As the hub, whose own machine was paused and is no longer: stay, and
    /// retire the copies of the spaces taken over from it now.
    pub(super) async fn stay_own(&self, daemon: &dyn Daemon) {
        let own = match self.own_member().await {
            Ok(own) => own,
            Err(error) => return log!("hub: could not read its own machine to stay: {error:#}"),
        };
        if let Err(error) = self.record_back(daemon, &own, None).await {
            log!("hub: could not record that its own machine stays: {error:#}");
        }
        self.retire_own(daemon, &own).await;
        // A release a crash cut off before the hub took it settles here, as
        // another machine's settles once its link opens.
        let ask = async |call| self.answer_own_unconfirmed(&own, call).await;
        self.settle_unconfirmed(daemon, ask).await;
    }

    /// As the hub: answer its own machine's question about the releases it
    /// never confirmed.
    async fn answer_own_unconfirmed(&self, own: &MemberId, call: Call) -> Result<Reply> {
        match call {
            Call::Unconfirmed { spaces } => {
                Ok(Reply::Unchosen(self.keep_unchosen(own, spaces).await?))
            }
            call => Err(anyhow::anyhow!(
                "its own machine asks the hub no {}",
                call.name()
            )),
        }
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
