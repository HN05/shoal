//! Taking over a space whose machine is offline from the package the hub
//! keeps of it. See `docs/design/hub.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context, Result};
use shoal_core::repository::ChildRepository;
use shoal_daemon_base::log::elapsed;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::packages::KeptPackage, protocol::RemovalMethod, space_names::SpaceSelector,
};

use super::PackageInput;
use super::takeover_notes::Left;
use crate::{
    model::{RemovedSpace, RestoredSpace},
    time::UnixTime,
    transfer::{Claim, PackageImport, PackageSource},
    {log, scope::Caller},
};

pub(super) struct Takeover {
    id: SpaceId,
    machine: String,
    kept: KeptPackage,
    /// Since when that machine had changes the package lacks, as it last
    /// reported.
    unsent_since: Option<UnixTime>,
}

impl Spaces {
    /// None for a space this machine has a record of, one whose machine is
    /// connected, one no package keeps, and while the hub cannot be asked,
    /// as a restore goes on then.
    pub(super) async fn takeover(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Option<Takeover>> {
        if self.keeps_record(selector) {
            return Ok(None);
        }
        match self.offline_package(daemon, selector).await {
            Ok(takeover) => Ok(takeover),
            Err(error) => {
                log!(
                    "hub: could not ask whether the hub keeps a package of space {selector}: {error:#}"
                );
                Ok(None)
            }
        }
    }

    /// As the hub answers.
    async fn offline_package(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Option<Takeover>> {
        let Some((machine, listed)) = daemon.hub().machine_of(selector).await? else {
            return Ok(None);
        };
        if machine.connected {
            return Ok(None);
        }
        let id = listed.space.id;
        let Some(kept) = daemon.hub().kept_package(&id).await? else {
            return Ok(None);
        };
        Ok(Some(Takeover {
            id,
            machine: machine.name,
            kept,
            unsent_since: listed.space.unsent_since,
        }))
    }

    /// Here, or for a space whose machine is offline, as the hub's package of
    /// it records it.
    pub async fn restorable_space(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<RemovedSpace> {
        let missing = match self.removed_space(selector).await {
            Ok(removed) => return Ok(removed),
            Err(missing) => missing,
        };
        match self.takeover(daemon, selector).await? {
            Some(takeover) => Ok(takeover.kept.record),
            None => Err(missing),
        }
    }

    pub(super) async fn takeover_candidate(
        &self,
        daemon: &dyn Daemon,
        takeover: Takeover,
        parent: &SpaceSelector,
        caller: &Caller,
    ) -> Result<RemovedSpace> {
        let kept = takeover.kept;
        let origin = match &kept.record.repository_id {
            Some(_) => Some(
                kept.remote_url
                    .as_deref()
                    .context("the exported repository has no origin")?,
            ),
            None => None,
        };
        let local = match origin {
            Some(url) => self.registered_destination(daemon, url, caller).await?,
            None => None,
        };
        let destination = match (local.as_ref(), origin) {
            (None, Some(url)) => ChildRepository::ToClone(url),
            (id, _) => ChildRepository::Local(id),
        };
        self.chosen_parent(daemon, parent, destination, Some(&takeover.id))
            .await?;
        Ok(kept.record)
    }

    /// Imports it under its ID for `caller`, warning of the changes its
    /// machine made that the package lacks.
    pub(super) async fn take_over_from_package(
        &self,
        daemon: &dyn Daemon,
        takeover: Takeover,
        parent: Option<&SpaceSelector>,
        caller: &Caller,
    ) -> Result<RestoredSpace> {
        let directory = tempfile::tempdir()?;
        let file = directory.path().join("package.shoal");
        daemon.relay().fetch_package(&takeover.id, &file).await?;
        let import = PackageImport {
            package: PackageSource::File(file.clone()),
            parent: parent.cloned(),
            repository: None,
            sessions: None,
            claim: Claim::Takeover,
        };
        let input = PackageInput::File(file);
        let imported = self.import_package(daemon, &import, input, caller).await?;
        let mut restored = imported.restored;
        let machine = takeover.machine.as_str();
        if let Some(taken_over) = &restored.taken_over {
            let told = Some((taken_over, Left::Away(machine)));
            (self.tell_moved_here(daemon, &restored.space.id, machine, told)).await;
        }
        let worktree = restored.space.worktree().is_some();
        let lacks = lacking((machine, worktree), takeover.unsent_since, UnixTime::now());
        restored.warnings.extend(lacks);
        Ok(restored)
    }

    /// Allowed only by the `admin` permission, since a takeover moves the
    /// space here as an import does.
    pub async fn ensure_takeover_allowed(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        parent: Option<&SpaceSelector>,
    ) -> Result<()> {
        let request = RemovalMethod::RestoreSpace {
            space: selector.clone(),
            parent: parent.cloned(),
        };
        daemon
            .coordination()
            .administer(daemon.coordination_daemon(), caller, &request, None)
            .await
    }
}

/// Names how old the oldest change `machine` made is at `now`, and where
/// that work goes: a workspace's, with a `worktree`, comes here as a
/// checkpoint once the machine returns. None for a package that has them
/// all.
pub fn lacking(
    (machine, worktree): (&str, bool),
    unsent_since: Option<UnixTime>,
    now: UnixTime,
) -> Option<String> {
    let since = unsent_since?;
    let goes = match worktree {
        true => "until the machine returns and sends it here as a checkpoint of the space",
        false => "in the machine's own record of the space",
    };
    Some(format!(
        "the package lacks changes machine {machine} made, the oldest {} ago; that work stays there {goes}",
        elapsed(now.duration_since(since)),
    ))
}

#[cfg(test)]
mod tests;
