//! The tree of spaces, which the store's parent links record. See
//! `docs/design/spaces.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use std::collections::HashMap;

use crate::removing::Removing;

use anyhow::{Result, bail, ensure};
use shoal_store::State;
use shoal_store::parent_records::{ListedParent, ParentLink, ParentWriter};

use crate::{
    model::{RepositoryPart, Space, SpaceRef},
    state::WorkspaceState,
};
pub use reads::{
    agent_runs, below_elsewhere, children, delegated, delegated_elsewhere, has_own, parent,
    parent_id, parent_ids, receiving_paths, removal_depth, with_agents,
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::tree::space_refs;
pub use shoal_store::tree::{
    OwnAgents, Receiver, TrackedAgents, first_absent_above, receiver_above, receiver_from, subtree,
};

impl Spaces {
    pub async fn within_subtree(&self, ancestor: &SpaceId, id: &SpaceId) -> Result<bool> {
        let (ancestor, id) = (ancestor.to_owned(), id.to_owned());
        self.store
            .read(move |db| Ok(subtree(db.state(), &ancestor).contains(&id)))
            .await
    }

    /// `id` first.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn subtree(&self, id: &SpaceId) -> Result<Vec<SpaceId>> {
        let id = id.to_owned();
        Ok(subtree(&self.store.state(), &id))
    }

    /// The spaces below it, nearest first.
    pub async fn spaces_taken_with(&self, id: &SpaceId) -> Result<Vec<SpaceRef>> {
        let id = id.to_owned();
        self.store
            .read(move |db| {
                let below = subtree(db.state(), &id).split_off(1);
                let mut refs = space_refs(db.state(), &below);
                Ok((below.iter())
                    .filter_map(|space| refs.remove(space))
                    .collect())
            })
            .await
    }

    /// The spaces directly below it, each of which comes before those below
    /// it, chats first.
    pub async fn taken_first(&self, id: &SpaceId) -> Result<Vec<SpaceRef>> {
        let id = id.to_owned();
        self.store
            .read(move |db| {
                let mut spaces = children(db, &id)?;
                spaces.sort_by(|a, b| {
                    (a.worktree.is_some(), &a.name).cmp(&(b.worktree.is_some(), &b.name))
                });
                Ok(spaces)
            })
            .await
    }

    /// Nearest first.
    pub async fn ancestors(&self, id: &SpaceId) -> Result<Vec<SpaceRef>> {
        Ok(shoal_store::tree::ancestors(&self.store.state(), id))
    }

    /// By name.
    pub async fn children(&self, id: &SpaceId) -> Result<Vec<SpaceRef>> {
        let id = id.to_owned();
        self.store.read(move |db| children(db, &id)).await
    }

    /// How many spaces here lie above each of `ids`.
    pub async fn depths(&self, ids: Vec<SpaceId>) -> Result<HashMap<SpaceId, usize>> {
        let ancestors = shoal_store::tree::ancestors_among(&self.store.state(), &ids);
        Ok((ancestors.into_iter())
            .map(|(id, above)| (id, above.len()))
            .collect())
    }

    /// Counts spaces on other machines too, as a recent reading of the hub's
    /// directory lists them, but not the children `gone`, which a cleanup
    /// run removes first, with the spaces below them.
    pub async fn has_spaces_below(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        gone: &[SpaceId],
    ) -> Result<bool> {
        let children = self.children(id).await?;
        if children.iter().any(|child| !gone.contains(&child.id)) {
            return Ok(true);
        }
        daemon.hub().below_elsewhere(id).await
    }

    /// Children without an agent of their own, and theirs in turn.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn delegated_spaces(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Vec<SpaceRef>> {
        let (id, own) = (id.to_owned(), daemon.executions().own_agents().await?);
        self.store.read(move |db| delegated(db, &id, &own)).await
    }

    /// The workspaces whose agents run, with those a chat's conversion made,
    /// whose agent runs there until it is handed over, while the daemon may
    /// not list it.
    pub async fn tracked_agents(&self, daemon: &dyn Daemon) -> TrackedAgents {
        let mut agents = daemon.executions().running_agent_workspaces().await;
        agents.extend(crate::conversions::pending::converting_to_workspaces(
            &self.store.state(),
        ));
        TrackedAgents::of(&agents)
    }

    /// Another machine keeps a parent only while the hub lists it as one
    /// that takes children. A space created here just before is listed
    /// only once this machine's report of it settles, and an earlier report
    /// may list it as still preparing. Refuses while the hub has not listed
    /// it as it is now.
    pub(crate) async fn parent_listed(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<()> {
        if id.is_built_in() {
            return Ok(());
        }
        if self.holds_space(&SpaceSelector::id(id)).await? {
            ensure!(
                daemon.hub().listed(id).await,
                "the hub has not listed the parent {id} yet, so the other machine would not \
                 find it; try again once this machine reports to the hub"
            );
        }
        Ok(())
    }

    /// Adds the parent and children of `space` that other joined machines
    /// run, which this machine's records name by ID only, as the hub lists
    /// them. A failed read leaves `space` as this machine reads it, since
    /// the operation that shows it has already happened.
    pub async fn add_tree_elsewhere<P: RepositoryPart>(
        &self,
        daemon: &dyn Daemon,
        space: &mut Space<P>,
    ) {
        let hub = daemon.hub();
        let read = async {
            let parent = match &space.parent {
                Some(_) => None,
                None => hub.parent_elsewhere(&space.id).await?,
            };
            anyhow::Ok((parent, hub.children_elsewhere(&space.id).await?))
        };
        match read.await {
            Ok(elsewhere) => join_tree_elsewhere(&mut space.parent, &mut space.children, elsewhere),
            Err(error) => crate::log!(
                "could not read the spaces around {} elsewhere: {error:#}",
                space.name
            ),
        }
    }

    /// The space `id` as a link names it as a parent: with what the hub
    /// lists of it when another joined machine runs it.
    pub async fn parent_link(&self, daemon: &dyn Daemon, id: SpaceId) -> Result<Parent> {
        if id.is_root() {
            return Ok(Parent::root());
        }
        let elsewhere = match self.find_space(&id).await? {
            Some(_) => None,
            None => {
                (daemon.hub().space_elsewhere(&id).await).map(|listed| ListedParent::of(&listed))
            }
        };
        Ok(Parent { id, elsewhere })
    }
}

/// A parent this machine's records name stays, and the children elsewhere
/// join those here, by name.
pub(crate) fn join_tree_elsewhere(
    parent: &mut Option<SpaceRef>,
    children: &mut Vec<SpaceRef>,
    (parent_elsewhere, children_elsewhere): (Option<SpaceRef>, Vec<SpaceRef>),
) {
    if parent.is_none() {
        *parent = parent_elsewhere;
    }
    if !children_elsewhere.is_empty() {
        children.extend(children_elsewhere);
        *children = by_name(std::mem::take(children));
    }
}

/// A parent a link names. The link keeps what the hub listed of a parent
/// another joined machine runs, so the events that name the parent name it
/// though this machine has no record of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parent {
    pub id: SpaceId,
    pub elsewhere: Option<ListedParent>,
}

impl Parent {
    pub fn root() -> Self {
        Self::by_id(SpaceId::root())
    }

    /// A parent that runs here, or one whose listing the caller lacks.
    pub fn by_id(id: SpaceId) -> Self {
        Self {
            id,
            elsewhere: None,
        }
    }

    /// The space `id` as the spaces it leaves here link to it once it ends
    /// here: by what it is now, since this machine keeps no record of it
    /// then.
    pub fn leaving(db: &Write<'_>, id: &SpaceId) -> Result<Self> {
        let here = shoal_store::tree::space_ref_of(&db.state(), id);
        Ok(Self {
            id: id.clone(),
            elsewhere: here.as_ref().map(ListedParent::of),
        })
    }
}

/// The parent must be a ready workspace or a chat of the same repository, or
/// a chat without a repository. It may be neither below `space` nor in the
/// worktree of a workspace there, since removal takes both first. Removal
/// reserves the parent first and rechecks its children afterwards, so a
/// child either precedes that recheck or is refused here.
pub fn ensure_parent(
    state: &State,
    repository_id: Option<&RepositoryId>,
    space: &SpaceId,
    parent: &SpaceId,
) -> Result<()> {
    ensure_child_allowed(state, repository_id, Some(space), parent)
}

pub(crate) fn ensure_child_allowed(
    state: &State,
    repository_id: Option<&RepositoryId>,
    child: Option<&SpaceId>,
    parent: &SpaceId,
) -> Result<()> {
    let name = ready_parent(state, repository_id, parent)?;
    ensure_not_machine_work(state, parent, &name)?;
    ensure!(
        child.is_none_or(|space| !subtree(state, space).contains(parent)),
        "{name} is below or in the space it would take as a child"
    );
    Ok(())
}

/// Refuses the space `parent`, named `name`, when it lies below the system
/// space: the machine's own work starts no spaces of its own, so none
/// escapes its restrictions, here or on another machine.
fn ensure_not_machine_work(state: &State, parent: &SpaceId, name: &str) -> Result<()> {
    let above = shoal_store::tree::ancestors(state, parent);
    ensure!(
        !above.iter().any(|space| space.id.is_system()),
        "{name} is the machine's own work, below the system space, which starts no spaces"
    );
    Ok(())
}

/// Refuses a workspace that is not ready.
pub fn ready_parent(
    state: &State,
    repository_id: Option<&RepositoryId>,
    parent: &SpaceId,
) -> Result<String> {
    let (name, state) = parent_in_repository(state, repository_id, parent)?;
    if let Some(state) = state {
        ensure!(
            state == WorkspaceState::Ready,
            "parent workspace is {state}; open a child below a ready workspace"
        );
    }
    Ok(name)
}

/// A chat without a repository takes children in any repository, and a
/// task's space takes none.
pub fn parent_in_repository(
    state: &State,
    repository_id: Option<&RepositoryId>,
    parent: &SpaceId,
) -> Result<(String, Option<WorkspaceState>)> {
    let Some(space) = shoal_store::spaces::space(state, parent) else {
        bail!("parent space {parent} no longer exists");
    };
    if let Some(task) = space.task {
        // None for the system space, which has no number.
        return Err(task.refusal(space.number.unwrap_or_default()));
    }
    let name = space.record.name.to_string();
    let repository = space.repository_id.as_ref();
    ensure!(
        repository.is_none() || repository == repository_id,
        "{name} is in another repository, and only a chat without a repository takes \
         children in other repositories"
    );
    Ok((name, shoal_store::spaces::workspace_state(state, parent)))
}

pub fn set_parent(db: &Write<'_>, space: &SpaceId, parent: &Parent) -> Result<()> {
    let before =
        shoal_store::parent_records::link(&db.state(), space).map(|link| link.parent_id.clone());
    let elsewhere = match crate::spaces::records::exists(&db.state(), &parent.id) {
        true => None,
        false => parent.elsewhere.clone(),
    };
    let link = ParentLink {
        space_id: space.clone(),
        parent_id: parent.id.clone(),
        elsewhere,
    };
    db.put(&ParentWriter::new(), link);
    if let Some(before) = before {
        shoal_store::journal::relinked(db, space, &before)?;
    }
    Ok(())
}

pub fn move_children_to_root(db: &Write<'_>, parent: &SpaceId) -> Result<()> {
    let root = Parent::root();
    for child in shoal_store::tree::children(&db.state(), parent) {
        set_parent(db, &child, &root)?;
    }
    Ok(())
}

pub(crate) fn ensure_restore_parent_free(
    state: &State,
    parent: &SpaceId,
    removing: &Removing,
    owners: &Removing,
) -> Result<()> {
    ensure!(
        !removing.reserved(parent) && !owners.reserved(parent),
        "a removal holds parent {parent}. Try again once it ends"
    );
    ensure!(
        !crate::spaces::export::records::taken::moving(state, parent),
        "a move holds parent {parent}. Try again once it ends"
    );
    Ok(())
}

pub(crate) fn place_opened(
    tx: &Write<'_>,
    repository: Option<&RepositoryId>,
    space: &SpaceId,
    parent: &Parent,
    [removing, owners]: &[Removing; 2],
) -> Result<()> {
    let state = tx.state();
    if shoal_store::removed_spaces::is_removed(&state, space) {
        ensure!(
            parent.elsewhere.is_some() || shoal_store::spaces::exists(&state, &parent.id),
            "the parent no longer exists"
        );
        ensure_restore_parent_free(&state, &parent.id, removing, owners)?;
    } else {
        ensure!(
            !removing.reserved(&parent.id),
            "parent {} is being removed",
            parent.id
        );
    }
    place_below(tx, repository, space, parent)
}

/// Call once [`ensure_parent`] finds that the parent takes the space. A
/// parent this machine does not have runs on another joined machine, as a
/// restore found, and that machine decides what it takes.
pub fn place_below(
    db: &Write<'_>,
    repository_id: Option<&RepositoryId>,
    space: &SpaceId,
    parent: &Parent,
) -> Result<()> {
    let here = shoal_store::spaces::exists(&db.state(), &parent.id);
    if here {
        ensure_parent(&db.state(), repository_id, space, &parent.id)?;
    }
    set_parent(db, space, parent)
}

/// Whether a removal `held` reserves any of `involved`, which a change of
/// a space's parent must not move between the spaces the removal listed.
pub(crate) fn reserved_by_removal<'a>(
    held: &[Removing; 2],
    mut involved: impl Iterator<Item = &'a SpaceId>,
) -> bool {
    involved.any(|id| held.iter().any(|removing| removing.reserved(id)))
}

pub mod move_up;
mod reads;
pub mod reparent;

/// `spaces` by name, those of one name in their order.
pub(crate) fn by_name(mut spaces: Vec<SpaceRef>) -> Vec<SpaceRef> {
    spaces.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
    spaces
}

#[cfg(test)]
mod tests;
