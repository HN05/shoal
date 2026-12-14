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

/// What the hub's directory tells a claim of the other machines.
#[derive(Debug, Default)]
pub(super) struct Elsewhere {
    /// Why the claim counted this machine's spaces only.
    pub(super) warnings: Vec<String>,
    /// The spaces of the claimant's ancestor line that only the directory
    /// shows, which this machine's workers leave out too.
    pub(super) line: HashSet<SpaceId>,
}

impl Links {
    /// Refuse a sole `claim` of `url` by `claimant` that a space of another
    /// machine works, naming this machine's workers too. Returns the line's
    /// spaces the directory shows, or why the claim counted this machine's
    /// spaces only: the hub cannot be reached.
    pub(super) async fn check_claim_elsewhere(
        &self,
        daemon: &dyn Daemon,
        url: &ItemRef,
        claimant: Claimant<'_>,
        claim: Claim,
    ) -> Result<Elsewhere> {
        let directory = match directory(daemon, url).await {
            Ok(Some(directory)) => directory,
            Ok(None) => return Ok(Elsewhere::default()),
            Err(unchecked) => {
                return Ok(Elsewhere {
                    warnings: vec![unchecked],
                    line: HashSet::new(),
                });
            }
        };
        let tree = self.tree(&directory).await?;
        let line = tree.line(claimant);
        let remote = remote_workers(&directory, url, &line);
        if claim == Claim::Shared || remote.is_empty() {
            return Ok(Elsewhere {
                warnings: Vec::new(),
                line,
            });
        }
        let local = self.local_workers(url, claimant, &line).await?;
        let all: Vec<Worker> = local.into_iter().chain(remote).collect();
        Err(workers::refusal(url, &all).into())
    }

    pub(super) async fn check_plan_elsewhere(
        &self,
        daemon: &dyn Daemon,
        url: &ItemRef,
        claimant: Claimant<'_>,
    ) -> Result<Elsewhere> {
        let directory = match directory(daemon, url).await {
            Ok(Some(directory)) => directory,
            Ok(None) => return Ok(Elsewhere::default()),
            Err(warning) => {
                return Ok(Elsewhere {
                    warnings: vec![warning],
                    ..Default::default()
                });
            }
        };
        let line = self.tree(&directory).await?.line(claimant);
        let planners = directory
            .spaces
            .iter()
            .chain(&directory.pooled)
            .filter(|listed| {
                listed.space.planning.as_ref() == Some(url) && !line.contains(&listed.space.id)
            })
            .map(|listed| worker(listed, &directory))
            .collect::<Vec<_>>();
        if !planners.is_empty() {
            return Err(workers::refusal(url, &planners).into());
        }
        Ok(Elsewhere {
            line,
            warnings: Vec::new(),
        })
    }

    /// The spaces of `claimant`'s ancestor line that only the hub's
    /// directory shows, for a claim of `url` that goes ahead whoever else
    /// works it; none while the hub cannot be reached.
    pub(super) async fn line_elsewhere(
        &self,
        daemon: &dyn Daemon,
        url: &ItemRef,
        claimant: Claimant<'_>,
    ) -> Result<HashSet<SpaceId>> {
        let Ok(Some(directory)) = directory(daemon, url).await else {
            return Ok(HashSet::new());
        };
        Ok(self.tree(&directory).await?.line(claimant))
    }

    /// The spaces of any machine that work `url`, besides those on
    /// `claimant`'s ancestor line; this machine's only while the hub cannot
    /// be reached.
    pub(crate) async fn issue_workers(
        &self,
        daemon: &dyn Daemon,
        url: &ItemRef,
        claimant: Claimant<'_>,
    ) -> Result<Vec<Worker>> {
        let directory = directory(daemon, url).await.ok().flatten();
        let line = match &directory {
            Some(directory) => self.tree(directory).await?.line(claimant),
            None => HashSet::new(),
        };
        let mut workers = self.local_workers(url, claimant, &line).await?;
        if let Some(directory) = &directory {
            workers.extend(remote_workers(directory, url, &line));
        }
        Ok(workers)
    }

    /// This machine's workers of `url` that `claimant` counts, besides
    /// those of `line`.
    async fn local_workers(
        &self,
        url: &ItemRef,
        claimant: Claimant<'_>,
        line: &HashSet<SpaceId>,
    ) -> Result<Vec<Worker>> {
        let (url, owned, line) = (url.clone(), Owned::of(claimant), line.clone());
        let records = self.records.clone();
        self.store
            .read(move |read| workers::workers(read, &*records, url.url(), owned.claimant(), &line))
            .await
    }

    /// The tree of spaces across machines: this machine's parents and
    /// those `directory` lists.
    async fn tree(&self, directory: &Directory) -> Result<Tree> {
        let local = local_parents(&self.store.state());
        let mut parents: HashMap<SpaceId, SpaceId> = local.into_iter().collect();
        parents.extend(
            (directory.spaces.iter().chain(&directory.pooled))
                .map(|listed| (listed.space.id.clone(), listed.space.parent.clone())),
        );
        Ok(Tree { parents })
    }
}

/// The hub's directory for a claim of `url`, none on a machine that joined
/// no hub, or why the claim counts this machine's spaces only.
async fn directory(daemon: &dyn Daemon, url: &ItemRef) -> Result<Option<Directory>, String> {
    daemon.hub().other_machines().await.map_err(|error| {
        log!("cannot read the hub's directory for {url}: {error:#}");
        format!(
            "the hub cannot be reached, so the other machines' spaces were not checked for {url}"
        )
    })
}

/// The spaces of `directory` that work `url`, besides those of `line`: those
/// another machine records, and the starts that wait in the hub's pool.
fn remote_workers(directory: &Directory, url: &ItemRef, line: &HashSet<SpaceId>) -> Vec<Worker> {
    (directory.spaces.iter().chain(&directory.pooled))
        .filter(|listed| listed.space.worked_issues().any(|issue| issue == url))
        .filter(|listed| !line.contains(&listed.space.id))
        .map(|listed| worker(listed, directory))
        .collect()
}

/// Each known space by the space above it, on any machine.
struct Tree {
    parents: HashMap<SpaceId, SpaceId>,
}

impl Tree {
    /// The spaces of `claimant`'s ancestor line: above it, and for an
    /// existing space, itself and those below it.
    fn line(&self, claimant: Claimant<'_>) -> HashSet<SpaceId> {
        let (top, own) = match claimant {
            Claimant::Space(id) => (id, Some(id)),
            Claimant::Below(parent) => (parent, None),
        };
        let mut line = self.above(top);
        line.insert(top.clone());
        if let Some(own) = own {
            let below = (self.parents.keys()).filter(|id| self.above(id).contains(own));
            line.extend(below.cloned().collect::<Vec<_>>());
        }
        line
    }

    /// The spaces above `id`.
    fn above(&self, id: &SpaceId) -> HashSet<SpaceId> {
        let mut seen = HashSet::new();
        let mut next = self.parents.get(id);
        while let Some(parent) = next {
            if !seen.insert(parent.clone()) {
                break;
            }
            next = self.parents.get(parent);
        }
        seen
    }
}

/// A [`Claimant`] the store's thread takes.
enum Owned {
    Space(SpaceId),
    Below(SpaceId),
}

impl Owned {
    fn of(claimant: Claimant<'_>) -> Self {
        match claimant {
            Claimant::Space(id) => Self::Space(id.clone()),
            Claimant::Below(parent) => Self::Below(parent.clone()),
        }
    }

    fn claimant(&self) -> Claimant<'_> {
        match self {
            Self::Space(id) => Claimant::Space(id),
            Self::Below(parent) => Claimant::Below(parent),
        }
    }
}

/// Each space of this machine below another with the space above it, which
/// may run on another machine.
fn local_parents(state: &shoal_store::State) -> Vec<(SpaceId, SpaceId)> {
    (shoal_store::parent_records::links(state))
        .map(|link| (link.space_id.clone(), link.parent_id.clone()))
        .collect()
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
        prs: space.assigned_prs().cloned().collect(),
    }
}

#[cfg(test)]
mod tests;
