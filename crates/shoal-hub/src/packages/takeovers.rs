//! Taking a space over from the package the hub keeps of it.
use std::{
    io::BufReader,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result, bail};
use rusqlite::Connection;
use shoal_core::fsutil::off_runtime;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{
    link::{Call, Reply},
    packages::KeptPackage,
};

use super::handovers::records::HandoverState;
use crate::{
    Hub, daemon::Daemon, directory::takeovers::owners_package, membership, session::unexpected,
    streams::Streams, time::UnixTime,
};

impl Hub {
    /// The package the hub keeps of the space `id`, whose machine is
    /// offline, as this machine would take the space over from it; none
    /// without one, while that machine is connected, and on a machine in
    /// no hub.
    pub async fn kept_package(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<KeptPackage>> {
        if self.is_hub(daemon) {
            return self.local_kept_package(id).await;
        }
        if self.store.read(membership::load).await?.is_none() {
            return Ok(None);
        }
        match self.through_hub(Call::Kept { space: id.clone() }).await? {
            Reply::Kept(kept) => Ok(kept.map(|kept| *kept)),
            reply => Err(unexpected(reply)),
        }
    }

    /// Write the package the hub keeps of the space `id` to the new file
    /// `file`, while its machine stays offline.
    pub async fn fetch_package(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        file: &Path,
    ) -> Result<()> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            let kept = self.takeable_package_file(id, &own).await?;
            let file = file.to_owned();
            return off_runtime::run(move || Ok(std::fs::copy(kept, file).map(drop)?)).await;
        }
        let calls = self.hub_calls().await?;
        let fetch = |stream| Call::Fetch {
            space: id.clone(),
            stream,
        };
        let mut incoming = calls.stream(fetch).await?;
        let path = file.to_owned();
        let output = off_runtime::run(move || {
            (std::fs::File::create_new(&path)).with_context(|| format!("create {}", path.display()))
        })
        .await?;
        incoming.write_to(output).await.map(drop)
    }

    /// As the hub: what it keeps of the space `id`, whose machine is
    /// offline, with the space as its package records it.
    pub(crate) async fn local_kept_package(&self, id: &SpaceId) -> Result<Option<KeptPackage>> {
        let Some((_, built_at)) = self.takeable_package(id, None).await? else {
            return Ok(None);
        };
        let path = self.package_path(id);
        let manifest = off_runtime::run(move || {
            let file =
                std::fs::File::open(&path).with_context(|| format!("open {}", path.display()))?;
            shoal_core::transfer::read_manifest(&mut BufReader::new(file))
        })
        .await?;
        Ok(Some(KeptPackage {
            record: manifest.space.record,
            built_at,
        }))
    }

    /// As the hub: write the package it keeps of the space `id`, whose
    /// machine is offline or handed it over to `taker`, on the stream
    /// `stream` of `streams`, in the background.
    pub(crate) async fn serve_fetch(
        self: &Arc<Self>,
        taker: &MemberId,
        id: &SpaceId,
        (streams, stream): (&Streams, u64),
    ) -> Result<()> {
        let path = self.takeable_package_file(id, taker).await?;
        let (mut out, _) = streams.answering(stream, false);
        tokio::spawn(async move {
            let written = out.write_file(&path).await;
            out.end(written.err().map(|error| format!("{error:#}")))
                .await;
        });
        Ok(())
    }

    /// The file of the package the hub keeps of the space `id` for `taker`.
    /// Refused without one, or while its machine is connected, unless that
    /// machine handed the space over to `taker`.
    async fn takeable_package_file(&self, id: &SpaceId, taker: &MemberId) -> Result<PathBuf> {
        if self.takeable_package(id, Some(taker)).await?.is_some() {
            return Ok(self.package_path(id));
        }
        let space = self.shown_space(id).await;
        bail!(
            "the hub keeps no package of space {space} whose machine is offline; while its machine is connected, shoal move {space} --machine moves it"
        )
    }

    /// The machine the directory lists the space `id` under, and when it built
    /// the package the hub keeps. Only while that machine is offline, or it
    /// handed the space over to `taker`.
    async fn takeable_package(
        &self,
        id: &SpaceId,
        taker: Option<&MemberId>,
    ) -> Result<Option<(MemberId, UnixTime)>> {
        let connected = self.connected_machines().await;
        let (space, taker) = (id.clone(), taker.cloned());
        let kept = self
            .store
            .read(move |tx| {
                let Some((owner, built_at)) = owners_package(tx, &space)? else {
                    return Ok(None);
                };
                let handed = match &taker {
                    Some(taker) => handed_to(tx, (&owner, &space), taker)?,
                    None => false,
                };
                Ok(Some((owner, built_at, handed)))
            })
            .await?;
        Ok(
            (kept.filter(|(owner, _, handed)| *handed || !connected.contains(owner)))
                .map(|(owner, built_at, _)| (owner, built_at)),
        )
    }
}

/// Whether the machine `owner` handed the space `space` over to `taker`,
/// which may then take it over while `owner` is still connected.
fn handed_to(
    tx: &Connection,
    (owner, space): (&MemberId, &SpaceId),
    taker: &MemberId,
) -> Result<bool> {
    let recorded = super::handovers::records::of_space(tx, owner, space)?;
    Ok(recorded.is_some_and(|recorded| {
        let standing = recorded.standing;
        let continuing = matches!(
            standing.state,
            HandoverState::Continuing | HandoverState::Importing
        );
        continuing && standing.handover.to.as_ref() == Some(taker)
    }))
}

#[cfg(test)]
mod tests;
