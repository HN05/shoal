//! The workers of an issue on the hub's other machines, which a claim on a
//! joined machine counts besides this machine's. See `docs/design/hub.md`.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use shoal_daemon_base::log;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::directory::{Directory, Listed},
    links::issue::{Claim, Worker},
};

use super::workers::{self, Claimant};
use crate::{Links, daemon::Daemon};

impl Links {
    /// Refuse a sole `claim` of `url` by `claimant` that a space of another
    /// machine works, naming this machine's workers too. Returns why the
    /// claim counted this machine's spaces only: the hub cannot be reached.
    pub(super) async fn check_claim_elsewhere(
        &self,
        daemon: &dyn Daemon,
        url: &ItemRef,
        claimant: Claimant<'_>,
        claim: Claim,
    ) -> Result<Vec<String>> {
        let directory = match daemon.hub().other_machines().await {
            Ok(Some(directory)) => directory,
            Ok(None) => return Ok(Vec::new()),
            Err(error) => {
                log!("cannot read the hub's directory for {url}: {error:#}");
                let unchecked = format!(
                    "the hub cannot be reached, so the other machines' spaces were not checked for {url}"
                );
                return Ok(vec![unchecked]);
            }
        };
        if claim == Claim::Shared {
            return Ok(Vec::new());
        }
        let remote = self.remote_workers(&directory, url, claimant).await?;
        if remote.is_empty() {
            return Ok(Vec::new());
        }
        let local = self.local_workers(url, claimant).await?;
        let all: Vec<Worker> = local.into_iter().chain(remote).collect();
        Err(workers::refusal(url, &all).into())
    }

    /// This machine's workers of `url` that `claimant` counts.
    async fn local_workers(&self, url: &ItemRef, claimant: Claimant<'_>) -> Result<Vec<Worker>> {
        let (url, owned) = (url.clone(), Owned::of(claimant));
        self.store
            .read(move |db| workers::workers(db, url.url(), owned.claimant()))
            .await
    }

    /// The spaces of `directory` that work `url`, besides those on the
    /// ancestor line of `claimant`, which spans machines.
    async fn remote_workers(
        &self,
        directory: &Directory,
        url: &ItemRef,
        claimant: Claimant<'_>,
    ) -> Result<Vec<Worker>> {
        let local = self.store.read(local_parents).await?;
        let mut parents: HashMap<SpaceId, SpaceId> = local.into_iter().collect();
        parents.extend((directory.spaces.iter()).filter_map(|listed| {
            let parent = listed.space.parent.clone()?;
            Some((listed.space.id.clone(), parent))
        }));
        let (top, below) = match claimant {
            Claimant::Space(id) => (Some(id), Some(id)),
            Claimant::Below(parent) => (parent, None),
        };
        let mut line = top.map(|top| above(&parents, top)).unwrap_or_default();
        line.extend(top.cloned());
        Ok((directory.spaces.iter())
            .filter(|listed| listed.space.issues.contains(url))
            .filter(|listed| !line.contains(&listed.space.id))
            .filter(|listed| below.is_none_or(|id| !above(&parents, &listed.space.id).contains(id)))
            .map(|listed| worker(listed, directory))
            .collect())
    }
}

/// A [`Claimant`] the store's thread takes.
enum Owned {
    Space(SpaceId),
    Below(Option<SpaceId>),
}

impl Owned {
    fn of(claimant: Claimant<'_>) -> Self {
        match claimant {
            Claimant::Space(id) => Self::Space(id.clone()),
            Claimant::Below(parent) => Self::Below(parent.cloned()),
        }
    }

    fn claimant(&self) -> Claimant<'_> {
        match self {
            Self::Space(id) => Claimant::Space(id),
            Self::Below(parent) => Claimant::Below(parent.as_ref()),
        }
    }
}

/// Each space of this machine with the space above it, which may run on
/// another machine.
fn local_parents(db: &rusqlite::Connection) -> Result<Vec<(SpaceId, SpaceId)>> {
    Ok(db
        .prepare("SELECT space_id,parent_id FROM space_parents")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The spaces above `id` by `parents`.
fn above(parents: &HashMap<SpaceId, SpaceId>, id: &SpaceId) -> HashSet<SpaceId> {
    let mut seen = HashSet::new();
    let mut next = parents.get(id);
    while let Some(parent) = next {
        if !seen.insert(parent.clone()) {
            break;
        }
        next = parents.get(parent);
    }
    seen
}

/// `listed` as a refusal names it, with its machine's name in `directory`.
fn worker(listed: &Listed, directory: &Directory) -> Worker {
    let space = &listed.space;
    let machine = (directory.machines.iter())
        .find(|machine| machine.id == listed.machine)
        .map_or_else(
            || listed.machine.to_string(),
            |machine| machine.name.clone(),
        );
    Worker {
        id: space.id.clone(),
        number: Some(space.number),
        name: space.name.clone(),
        machine: Some(machine),
        prs: space.prs.clone(),
    }
}

#[cfg(test)]
mod tests;
