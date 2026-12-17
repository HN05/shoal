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

#[derive(Debug, Default)]
pub(super) struct Elsewhere {
    pub(super) warnings: Vec<String>,
    pub(super) line: HashSet<SpaceId>,
}

impl Links {
    /// Returns the line's spaces the directory shows, or why the claim
    /// counted this machine's spaces only: the hub cannot be reached.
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

async fn directory(daemon: &dyn Daemon, url: &ItemRef) -> Result<Option<Directory>, String> {
    daemon.hub().other_machines().await.map_err(|error| {
        log!("cannot read the hub's directory for {url}: {error:#}");
        format!(
            "the hub cannot be reached, so the other machines' spaces were not checked for {url}"
        )
    })
}

fn remote_workers(directory: &Directory, url: &ItemRef, line: &HashSet<SpaceId>) -> Vec<Worker> {
    (directory.spaces.iter().chain(&directory.pooled))
        .filter(|listed| listed.space.worked_issues().any(|issue| issue == url))
        .filter(|listed| !line.contains(&listed.space.id))
        .map(|listed| worker(listed, directory))
        .collect()
}

struct Tree {
    parents: HashMap<SpaceId, SpaceId>,
}

impl Tree {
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

fn local_parents(state: &shoal_store::State) -> Vec<(SpaceId, SpaceId)> {
    (shoal_store::parent_records::links(state))
        .map(|link| (link.space_id.clone(), link.parent_id.clone()))
        .collect()
}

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
