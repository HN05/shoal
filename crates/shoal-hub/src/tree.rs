//! The tree of spaces across joined machines, whose parent may run on
//! another machine.
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::callers::reach::Question;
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

impl Hub {
    /// The spaces above the space `id` from the first one this machine
    /// does not have, nearest first, as the hub's directory lists them;
    /// none when every space above it is here, or while the hub cannot be
    /// asked.
    pub async fn ancestors_elsewhere(&self, daemon: &dyn Daemon, id: &SpaceId) -> Vec<SpaceId> {
        match self.try_ancestors_elsewhere(daemon, id).await {
            Ok(ancestors) => ancestors,
            Err(error) => {
                log!("hub: could not read the spaces above {id}: {error:#}");
                Vec::new()
            }
        }
    }

    /// This machine's spaces below the space `root` through spaces on other
    /// machines: those whose parent elsewhere is below `root` there, as the
    /// hub lists it, or as it last did while it cannot be asked.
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

    /// Whether the hub lists the space `id` on another machine, so a space here
    /// may have it as its parent. While the hub cannot be asked, the tree this
    /// machine last learned decides.
    pub async fn runs_elsewhere(&self, daemon: &dyn Daemon, id: &SpaceId) -> bool {
        self.space_elsewhere(daemon, id).await.is_some()
    }

    /// The space `id` as the hub lists it on another machine, or as the tree
    /// this machine last learned does while the hub cannot be asked.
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

    /// Whether a space below the space `root`, reached through another
    /// machine, sends `root`'s agent reports through the hub: its agent can
    /// still report on its own, or it watches items whose activity it passes
    /// up to that agent. While the hub cannot be asked, the tree this machine
    /// last learned decides, which keeps neither.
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

    /// Whether a space above the space `id` on another machine has an
    /// agent, which may work in it; true while the hub cannot be asked
    /// whether one does, as when this machine is offline.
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

    /// Whether `caller` answers yes to `question` for the space `id`, which
    /// another machine runs: it is below the caller's space or a space its
    /// command was granted for the question, or is one, as the hub lists the
    /// tree.
    pub async fn reaches_elsewhere(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
        question: Question,
    ) -> Result<bool> {
        let Some(root) = daemon.scopes().reach_root(caller, question).await? else {
            return Ok(true);
        };
        let Some((_, directory)) = self.directory_or_known(daemon).await? else {
            return Ok(false);
        };
        let mut roots = std::iter::once(&root).chain(caller.granted_roots(question));
        Ok(roots.any(|root| reaches_in(&directory, root, id)))
    }

    /// The spaces with an agent above the space `id` on other machines,
    /// which may decide what it passes up, nearest first, leaving out those
    /// of offline machines when `online`; none while the hub cannot be
    /// asked.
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

    /// The spaces with an agent from the space `id`, which another machine
    /// runs, up, nearest first, as [`Self::deciders_elsewhere`] lists those
    /// above it.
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

    /// The space above the space `id` when it runs on another machine, as a
    /// record of `id` names it, so a move or restore keeps it; its name as
    /// the hub last listed it, or its ID while it cannot be asked.
    pub async fn parent_elsewhere(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<SpaceRef>> {
        let owned = id.clone();
        let records = self.records.clone();
        let parent = (self.store)
            .read(move |db| Ok(records.spaces().parent_id(db.state(), &owned)))
            .await?;
        let Some(parent) = parent else {
            return Ok(None);
        };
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

    /// The spaces directly below the space `id` that other machines run, as
    /// the hub lists them, or as it last did while it cannot be asked.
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

    /// Refuse the space `parent`, which runs on another machine, as the parent
    /// of the space `space` of `repository`, none for a new one. Decides by
    /// what the parent's machine last reported to the hub, as a parent here is
    /// refused. The parent must be a ready workspace or a chat of the same
    /// repository by origin, or a chat without one, and not below `space`.
    pub async fn ensure_parent_elsewhere(
        &self,
        daemon: &dyn Daemon,
        space: Option<&SpaceId>,
        repository: Option<&RepositoryId>,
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
            Some(id) => self.repository_origin(daemon, id).await?,
            None => None,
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

    /// The effective permissions of the first space above the space `id` that
    /// runs on another machine, as its machine reports them, as
    /// [`Self::space_permissions_elsewhere`] reads them. Returns none when
    /// every space above it is here or that space is gone, which leaves the
    /// space wider than no parent.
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

    /// The effective permissions of the space `id`, which another machine
    /// runs, as its machine reports them. For a chat without a repository,
    /// they are its tree's modes resolved in `repository`, where the action
    /// is. Returns none once no machine lists it.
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

    /// What the machine of the first space above the space `id` that runs
    /// elsewhere reports of that space's permissions, as
    /// [`Self::reported_of`] reads them; none when every space above it is
    /// here or that space is gone.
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

    /// The first space above the space `id` that this machine does not
    /// have.
    async fn first_absent_above(&self, id: &SpaceId) -> Result<Option<SpaceId>> {
        let owned = id.clone();
        let records = self.records.clone();
        (self.store)
            .read(move |db| records.spaces().first_absent_above(db, &owned))
            .await
    }

    /// What the machine of the space `id`, which another machine runs,
    /// reports of its permissions; none once no machine lists it, as a
    /// removed parent here leaves the space at the top level. A space that
    /// waits in the hub's pool caps nothing of its own yet, so its nearest
    /// space above that a machine runs reports for it. While the hub
    /// cannot be asked, what it last reported stands; a machine that never
    /// read it refuses, rather than leave a space wider than it allows. A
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

    /// The repository of the space `id`, which another machine runs, as
    /// this machine knows it by the origin the hub lists it with.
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

    /// The origin of the repository of the space `id`, which another
    /// machine runs, as the hub lists it; none for a chat without one.
    async fn origin_elsewhere(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<Option<String>> {
        let repository = self.listed_repository(daemon, id).await?;
        Ok(repository.and_then(|repository| repository.origin))
    }

    /// The URL the origin of the repository of the space `id`, which
    /// another machine runs, is cloned from, as that machine reports it.
    pub async fn origin_url_elsewhere(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<String>> {
        let repository = self.listed_repository(daemon, id).await?;
        Ok(repository.and_then(|repository| repository.url))
    }

    /// The repository of the space `id`, which another machine runs, as
    /// the hub lists it; none for a chat without one.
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

    /// The origin other machines know the registered repository `id` by.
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

    /// The spaces above the space `id` on other machines, nearest first,
    /// with the hub's directory that lists them: from the first one above
    /// it this machine does not have, or for a space elsewhere, from its
    /// own parent there.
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

/// The spaces of `chain` that `directory` lists with an agent, on a
/// connected machine too when `online`.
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

/// What a machine reports of a space's permissions: its effective ones,
/// and for a chat without a repository its tree's modes.
pub(super) type Reported = (Option<Permissions>, Vec<ChainedMode>);

/// Whether a scope that reaches the space `root` reaches the space `id`
/// as `directory` lists the tree: `id` is below `root`, or is it.
pub(super) fn reaches_in(directory: &Directory, root: &SpaceId, id: &SpaceId) -> bool {
    chain_from(directory, id.clone()).contains(root)
}

/// Whether `directory` lists a space below `root`, on a machine other than
/// `here` or below one, whose agent can still report on its own, or that
/// awaits its items' activity and passes it up to `root`'s agent, since
/// neither it nor a space between them has an agent of its own. This machine's own tree
/// decides the rest.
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

/// The space whose permissions cap the space `id`, as `directory` lists it:
/// `id` itself, or past the spaces that wait in the hub's pool, the nearest
/// above them a machine runs; none at the top of the tree.
fn capping<'a>(directory: &'a Directory, id: &SpaceId) -> Option<&'a Listed> {
    let mut id = id.clone();
    // A tree has no more levels than spaces, which bounds a cycle.
    for _ in 0..=directory.pooled.len() {
        let listed = (directory.tree_spaces()).find(|listed| listed.space.id == id)?;
        if !listed.space.pooled {
            return Some(listed);
        }
        id = listed.space.parent.clone()?;
    }
    None
}

/// `first` and the spaces above it in `directory`, nearest first.
pub(crate) fn chain_from(directory: &Directory, first: SpaceId) -> Vec<SpaceId> {
    let parents: HashMap<&SpaceId, Option<&SpaceId>> = (directory.tree_spaces())
        .map(|listed| (&listed.space.id, listed.space.parent.as_ref()))
        .collect();
    let mut chain = vec![first];
    // A tree has no more levels than spaces, which bounds a cycle.
    while chain.len() <= parents.len() {
        let last = chain.last().expect("the chain starts with a space");
        match parents.get(last).copied().flatten() {
            Some(parent) => chain.push(parent.clone()),
            None => break,
        }
    }
    chain
}

/// Refuses `parent`, named `name`, when `directory` shows it below the
/// system space: the machine's own work starts no spaces on any machine.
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

/// Whether a space in `status` takes children: a workspace only once it is
/// ready, while it is not being changed or removed.
/// Refuses a parent whose state takes no children, or a task's space,
/// which takes none.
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
