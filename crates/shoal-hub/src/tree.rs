use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::callers::reach::{Need, Question};
use std::collections::HashMap;

use anyhow::{Result, bail, ensure};
use shoal_ids::{member_ids::MemberId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    config::permissions::Permissions,
    hub::{
        directory::{Directory, Listed, RepositoryOrigin, SpaceSummary},
        routing::ChainedMode,
    },
    list_status::ListStatus,
    model::SpaceRef,
    space_names::SpaceName,
};

use crate::{Hub, daemon::Daemon, log};
use shoal_core::launches::SpaceRepository;
use shoal_core::repository::{ChildRepository, url_key};

impl Hub {
    pub async fn ancestors_elsewhere(&self, daemon: &dyn Daemon, id: &SpaceId) -> Vec<SpaceId> {
        match self.try_ancestors_elsewhere(daemon, id).await {
            Ok(ancestors) => ancestors,
            Err(error) => {
                log!("hub: could not read the spaces above {id}: {error:#}");
                Vec::new()
            }
        }
    }

    pub async fn reached_through_elsewhere(
        &self,
        daemon: &dyn Daemon,
        root: &SpaceId,
    ) -> Vec<SpaceId> {
        let found = async {
            let records = self.records.clone();
            let pairs = (self.store)
                .read(move |db| records.spaces().below_elsewhere(db))
                .await?;
            if pairs.is_empty() {
                return anyhow::Ok(Vec::new());
            }
            let Some((_, directory)) = self.directory_or_known(daemon).await? else {
                return Ok(Vec::new());
            };
            let reached = pairs
                .into_iter()
                .filter(|(_, parent)| chain_from(&directory, parent.clone()).contains(root));
            Ok(reached.map(|(child, _)| child).collect())
        };
        match found.await {
            Ok(reached) => reached,
            Err(error) => {
                log!("hub: could not read the spaces below {root} elsewhere: {error:#}");
                Vec::new()
            }
        }
    }

    pub async fn runs_elsewhere(&self, daemon: &dyn Daemon, id: &SpaceId) -> bool {
        self.space_elsewhere(daemon, id).await.is_some()
    }

    pub async fn space_elsewhere(&self, daemon: &dyn Daemon, id: &SpaceId) -> Option<SpaceRef> {
        match self.directory_or_known(daemon).await {
            Ok(Some((machine, directory))) => (directory.tree_spaces())
                .find(|listed| &listed.space.id == id && listed.away_from(&machine))
                .map(crate::removal::space_ref),
            Ok(None) => None,
            Err(error) => {
                log!("hub: could not ask which machine has space {id}: {error:#}");
                None
            }
        }
    }

    pub async fn awaits_below_elsewhere(&self, daemon: &dyn Daemon, root: &SpaceId) -> bool {
        match self.directory_or_known(daemon).await {
            Ok(Some((machine, directory))) => awaits_below(&directory, &machine, root),
            Ok(None) => false,
            Err(error) => {
                log!("hub: could not read the work below {root} elsewhere: {error:#}");
                false
            }
        }
    }

    /// True while the hub cannot be asked, as when this machine is offline.
    pub async fn coordinator_elsewhere(&self, daemon: &dyn Daemon, id: &SpaceId) -> bool {
        match self.chain_above(daemon, id).await {
            Ok(Some((chain, directory))) => !with_agents(chain, &directory, false).is_empty(),
            Ok(None) => false,
            Err(error) => {
                log!("hub: taking space {id} as worked on from elsewhere: {error:#}");
                true
            }
        }
    }

    pub async fn reaches_elsewhere(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
        question: Question,
    ) -> Result<bool> {
        let reach = daemon
            .scopes()
            .reach(caller, Need::reading(question))
            .await?;
        let Some(mut roots) = reach.roots() else {
            return Ok(true);
        };
        let Some((_, directory)) = self.directory_or_known(daemon).await? else {
            return Ok(false);
        };
        Ok(roots.any(|root| reaches_in(&directory, root, id)))
    }

    pub async fn deciders_elsewhere(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        online: bool,
    ) -> Vec<SpaceId> {
        let found = async {
            let Some((chain, directory)) = self.chain_above(daemon, id).await? else {
                return Ok(Vec::new());
            };
            anyhow::Ok(with_agents(chain, &directory, online))
        };
        match found.await {
            Ok(deciders) => deciders,
            Err(error) => {
                log!("hub: could not read the spaces above {id}: {error:#}");
                Vec::new()
            }
        }
    }

    pub async fn deciders_from_elsewhere(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        online: bool,
    ) -> Vec<SpaceId> {
        let found = async {
            let Some((_, directory)) = self.hub_directory(daemon).await? else {
                return Ok(Vec::new());
            };
            let chain = chain_from(&directory, id.clone());
            anyhow::Ok(with_agents(chain, &directory, online))
        };
        match found.await {
            Ok(deciders) => deciders,
            Err(error) => {
                log!("hub: could not read the spaces from {id} up: {error:#}");
                Vec::new()
            }
        }
    }

    /// Named as a record of `id` names it, so a move or restore keeps it.
    pub async fn parent_elsewhere(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<SpaceRef>> {
        if id.is_root() {
            return Ok(None);
        }
        let parent = self.records.spaces().parent_id(&self.store.state(), id)?;
        if daemon.spaces().find_space(&parent).await?.is_some() {
            return Ok(None);
        }
        let listed = match self.hub_directory(daemon).await {
            Ok(Some((_, directory))) => directory
                .tree_spaces()
                .find(|l| l.space.id == parent)
                .cloned(),
            _ => None,
        };
        let (name, worktree) = match listed {
            Some(listed) => (listed.space.name, listed.space.worktree),
            None => (SpaceName::derive(parent.as_str(), "parent"), None),
        };
        Ok(Some(SpaceRef {
            id: parent,
            name,
            worktree,
        }))
    }

    pub async fn child_refs_elsewhere(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Vec<SpaceRef>> {
        let children = self.children_elsewhere(daemon, id).await?;
        Ok((children.iter())
            .map(|(listed, _)| crate::removal::space_ref(listed))
            .collect())
    }

    pub async fn ensure_parent_elsewhere(
        &self,
        daemon: &dyn Daemon,
        space: Option<&SpaceId>,
        repository: ChildRepository<'_>,
        parent: &SpaceId,
    ) -> Result<()> {
        let Some((_, directory)) = self.directory_or_known(daemon).await? else {
            bail!("this machine is in no network that lists space {parent}");
        };
        let Some(listed) = (directory.tree_spaces()).find(|listed| &listed.space.id == parent)
        else {
            bail!("parent space {parent} no longer exists");
        };
        let summary = &listed.space;
        parent_takes_children(summary)?;
        ensure_not_machine_work(&directory, parent, &summary.name)?;
        let origin = match repository {
            ChildRepository::Local(Some(id)) => self.repository_origin(daemon, id).await?,
            ChildRepository::Local(None) => None,
            ChildRepository::ToClone(origin) => Some(url_key(origin)),
        };
        let any_repository = summary.worktree.is_none() && summary.repository.is_none();
        let same = match (&summary.repository, &origin) {
            (Some(theirs), Some(ours)) => theirs.origin.as_ref() == Some(ours),
            _ => false,
        };
        ensure!(
            any_repository || same,
            "parent {} belongs to another repository",
            summary.name
        );
        ensure!(
            !space.is_some_and(|space| chain_from(&directory, parent.clone()).contains(space)),
            "parent {} is below the space it would take",
            summary.name
        );
        Ok(())
    }

    pub async fn permissions_elsewhere(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        repository: Option<&RepositoryId>,
    ) -> Result<Option<Permissions>> {
        let Some(first) = self.first_absent_above(id).await? else {
            return Ok(None);
        };
        (self.space_permissions_elsewhere(daemon, &first, repository)).await
    }

    pub async fn space_permissions_elsewhere(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        repository: Option<&RepositoryId>,
    ) -> Result<Option<Permissions>> {
        let Some((permissions, chain)) = self.reported_of(daemon, id).await? else {
            return Ok(None);
        };
        match (repository, permissions) {
            (Some(repository), _) if !chain.is_empty() => daemon
                .permissions()
                .chained_permissions(&chain, repository)
                .await
                .map(Some),
            (_, Some(permissions)) => Ok(Some(permissions)),
            (_, None) => bail!("the hub has no permissions of space {id}"),
        }
    }

    pub async fn reported_above(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<Reported>> {
        let Some(first) = self.first_absent_above(id).await? else {
            return Ok(None);
        };
        self.reported_of(daemon, &first).await
    }

    async fn first_absent_above(&self, id: &SpaceId) -> Result<Option<SpaceId>> {
        let owned = id.clone();
        let records = self.records.clone();
        (self.store)
            .read(move |db| records.spaces().first_absent_above(db, &owned))
            .await
    }

    /// While the hub cannot be asked, what it last reported stands; a machine
    /// that never read it refuses, rather than leave a space wider than it allows. A
    /// link the daemon still opens is waited for, so that a restore at its
    /// start finds the hub.
    async fn reported_of(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<Option<Reported>> {
        let reported = match self.opened_hub_directory(daemon).await {
            Ok(directory) => {
                let directory = directory.map(|(_, directory)| directory);
                let listed = (directory.as_ref()).and_then(|directory| capping(directory, id));
                let Some(listed) = listed else {
                    return Ok(None);
                };
                let reported = (listed.space.permissions, listed.space.chat_modes.clone());
                (self.reported_permissions.lock().unwrap()).insert(id.clone(), reported.clone());
                reported
            }
            Err(error) => {
                let last = self.reported_permissions.lock().unwrap().get(id).cloned();
                // The refusal's reason stays in the chain: a caller retries
                // once the hub is reachable again.
                last.ok_or_else(|| {
                    (crate::session::unreachable_if_cut(error)).context(format!(
                        "the permissions of space {id}, on another machine, cannot be read"
                    ))
                })?
            }
        };
        Ok(Some(reported))
    }

    pub async fn repository_elsewhere(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<SpaceRepository> {
        let Some(origin) = self.origin_elsewhere(daemon, id).await? else {
            return Ok(SpaceRepository::Without);
        };
        let repositories = daemon.registrations().repositories().await?;
        let registered =
            crate::repository::with_origin(&repositories, &origin, &shoal_git::origins()).await;
        Ok(match registered {
            Some(repository) => SpaceRepository::Registered(repository.id.clone()),
            None => SpaceRepository::Unregistered,
        })
    }

    async fn origin_elsewhere(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<Option<String>> {
        let repository = self.listed_repository(daemon, id).await?;
        Ok(repository.and_then(|repository| repository.origin))
    }

    pub async fn origin_url_elsewhere(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<String>> {
        let repository = self.listed_repository(daemon, id).await?;
        Ok(repository.and_then(|repository| repository.url))
    }

    async fn listed_repository(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<RepositoryOrigin>> {
        let Some((_, directory)) = self.directory_or_known(daemon).await? else {
            return Ok(None);
        };
        let listed = (directory.tree_spaces()).find(|listed| &listed.space.id == id);
        Ok(listed.and_then(|listed| listed.space.repository.clone()))
    }

    async fn repository_origin(
        &self,
        daemon: &dyn Daemon,
        id: &RepositoryId,
    ) -> Result<Option<String>> {
        let repositories = daemon.registrations().repositories().await?;
        let Some(repository) = repositories.iter().find(|repository| &repository.id == id) else {
            return Ok(None);
        };
        Ok(shoal_git::origins()
            .identity(&repository.source)
            .await
            .unwrap_or_default())
    }

    async fn try_ancestors_elsewhere(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Vec<SpaceId>> {
        Ok(self
            .chain_above(daemon, id)
            .await?
            .map(|(chain, _)| chain)
            .unwrap_or_default())
    }

    async fn chain_above(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<(Vec<SpaceId>, Directory)>> {
        let start = match daemon.spaces().find_space(id).await? {
            Some(_) => {
                let Some(first) = self.first_absent_above(id).await? else {
                    return Ok(None);
                };
                Some(first)
            }
            None => None,
        };
        let Some((_, directory)) = self.hub_directory(daemon).await? else {
            return Ok(None);
        };
        let chain = match start {
            Some(first) => chain_from(&directory, first),
            None => chain_from(&directory, id.clone()).split_off(1),
        };
        Ok(Some((chain, directory)))
    }
}

fn with_agents(chain: Vec<SpaceId>, directory: &Directory, online: bool) -> Vec<SpaceId> {
    let listed: HashMap<&SpaceId, &Listed> = (directory.spaces.iter())
        .map(|listed| (&listed.space.id, listed))
        .collect();
    let decides = |id: &SpaceId| {
        listed.get(id).is_some_and(|listed| {
            let connected = (directory.machine(&listed.machine)).is_some_and(|m| m.connected);
            listed.space.agent && (connected || !online)
        })
    };
    chain.into_iter().filter(|id| decides(id)).collect()
}

pub(super) type Reported = (Option<Permissions>, Vec<ChainedMode>);

pub(super) fn reaches_in(directory: &Directory, root: &SpaceId, id: &SpaceId) -> bool {
    chain_from(directory, id.clone()).contains(root)
}

fn awaits_below(directory: &Directory, here: &MemberId, root: &SpaceId) -> bool {
    let listed: HashMap<&SpaceId, &Listed> = (directory.spaces.iter())
        .map(|listed| (&listed.space.id, listed))
        .collect();
    directory.spaces.iter().any(|below| {
        let chain = chain_from(directory, below.space.id.clone());
        let Some(at) = chain.iter().position(|id| id == root).filter(|at| *at > 0) else {
            return false;
        };
        let between: Vec<&Listed> = (chain[1..at].iter())
            .filter_map(|id| listed.get(id).copied())
            .collect();
        let crosses = &below.machine != here || between.iter().any(|up| &up.machine != here);
        let passes_up = !below.space.own_agent && between.iter().all(|up| !up.space.own_agent);
        crosses && (below.space.works || (below.space.awaits_activity && passes_up))
    })
}

fn capping<'a>(directory: &'a Directory, id: &SpaceId) -> Option<&'a Listed> {
    let mut id = id.clone();
    // A tree has no more levels than spaces, which bounds a cycle.
    for _ in 0..=directory.pooled.len() {
        let listed = (directory.tree_spaces()).find(|listed| listed.space.id == id)?;
        if !listed.space.pooled {
            return Some(listed);
        }
        id = listed.space.parent.clone();
    }
    None
}

pub(crate) fn chain_from(directory: &Directory, first: SpaceId) -> Vec<SpaceId> {
    let parents: HashMap<&SpaceId, &SpaceId> = (directory.tree_spaces())
        .map(|listed| (&listed.space.id, &listed.space.parent))
        .collect();
    let mut chain = vec![first];
    // A tree has no more levels than spaces, which bounds a cycle.
    while chain.len() <= parents.len() {
        let last = chain.last().expect("the chain starts with a space");
        match parents.get(last).copied() {
            Some(parent) => chain.push(parent.clone()),
            None => break,
        }
    }
    chain
}

/// The machine's own work starts no spaces on any machine.
fn ensure_not_machine_work(
    directory: &Directory,
    parent: &SpaceId,
    name: impl std::fmt::Display,
) -> Result<()> {
    let above = chain_from(directory, parent.clone());
    ensure!(
        !above.iter().skip(1).any(SpaceId::is_system),
        "{name} is the machine's own work, below the system space, which starts no spaces"
    );
    Ok(())
}

fn parent_takes_children(summary: &SpaceSummary) -> Result<()> {
    if let Some(task) = summary.task {
        return Err(task.refusal(summary.number));
    }
    ensure!(
        takes_children(summary.status),
        "parent {} is {}; open a child below a ready workspace",
        summary.name,
        summary.status.label()
    );
    Ok(())
}

pub(super) fn takes_children(status: ListStatus) -> bool {
    !matches!(
        status,
        ListStatus::Preparing
            | ListStatus::PreparationBlocked
            | ListStatus::Stopping
            | ListStatus::Removing
            | ListStatus::Moving
            | ListStatus::Reconciling
            | ListStatus::Restoring
            | ListStatus::Updating
            | ListStatus::Failed
    )
}

#[cfg(test)]
mod tests;
