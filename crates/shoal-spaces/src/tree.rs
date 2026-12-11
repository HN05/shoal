//! The tree of spaces, which `space_parents` records. See
//! `docs/design/spaces.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_store::Write;
use shoal_store::among::Among;
use std::collections::HashMap;

use crate::removing::Removing;

use anyhow::{Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use shoal_store::parent_records::{ListedParent, ParentRecord, StoredParent};
use shoal_store::records::Json;

use crate::{
    model::{RepositoryPart, Space, SpaceRef, SpaceTask},
    state::WorkspaceState,
};
use reads::taken;
pub use reads::{
    agent_runs, below_elsewhere, children, delegated, delegated_elsewhere, has_own, parent,
    parent_id, parent_ids, receiving_paths, removal_depth, subtree_query, with_agents,
};
use shoal_protocol::space_names::SpaceSelector;
pub use shoal_store::tree::{
    OwnAgents, Receiver, TrackedAgents, first_absent_above, receiver_above, receiver_from, subtree,
};
use shoal_store::tree::{parent_links, space_ref};

impl Spaces {
    pub async fn within_subtree(&self, ancestor: &SpaceId, id: &SpaceId) -> Result<bool> {
        let (ancestor, id) = (ancestor.to_owned(), id.to_owned());
        self.store
            .read(move |db| Ok(subtree(db, &ancestor)?.contains(&id)))
            .await
    }

    /// `id` first.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn subtree(&self, id: &SpaceId) -> Result<Vec<SpaceId>> {
        let id = id.to_owned();
        self.store.read(move |db| subtree(db, &id)).await
    }

    /// The spaces below it, nearest first.
    pub async fn spaces_taken_with(&self, id: &SpaceId) -> Result<Vec<SpaceRef>> {
        let id = id.to_owned();
        self.store
            .read(move |db| {
                Ok(db
                    .prepare(&format!(
                        "{} SELECT spaces.id,spaces.record AS space_record,workspaces.id IS NOT NULL,workspaces.branch
                            FROM taken JOIN spaces USING(id) LEFT JOIN workspaces ON workspaces.id=spaces.id
                            WHERE depth > 0 ORDER BY depth, spaces.id",
                        taken()
                    ))?
                    .query_map([id], space_ref)?
                    .collect::<rusqlite::Result<_>>()?)
            })
            .await
    }

    /// The spaces directly below it, each of which comes before those below
    /// it, chats first.
    pub async fn taken_first(&self, id: &SpaceId) -> Result<Vec<SpaceRef>> {
        let id = id.to_owned();
        self.store
            .read(move |db| {
                let mut spaces: Vec<SpaceRef> = db
                    .prepare(&format!(
                        "SELECT spaces.id,spaces.record AS space_record,workspaces.id IS NOT NULL,workspaces.branch
                            FROM {} AS first
                            JOIN spaces ON spaces.id=first.space_id
                            LEFT JOIN workspaces ON workspaces.id=spaces.id
                            WHERE first.parent_id=?1",
                        parent_links()
                    ))?
                    .query_map([id], space_ref)?
                    .collect::<rusqlite::Result<_>>()?;
                spaces.sort_by(|a, b| {
                    (a.worktree.is_some(), &a.name).cmp(&(b.worktree.is_some(), &b.name))
                });
                Ok(spaces)
            })
            .await
    }

    /// Nearest first.
    pub async fn ancestors(&self, id: &SpaceId) -> Result<Vec<SpaceRef>> {
        let id = id.to_owned();
        self.store
            .read(move |db| shoal_store::tree::ancestors(db, &id))
            .await
    }

    /// By name.
    pub async fn children(&self, id: &SpaceId) -> Result<Vec<SpaceRef>> {
        let id = id.to_owned();
        self.store.read(move |db| children(db, &id)).await
    }

    /// How many spaces lie above each of the spaces `ids` here; none for a
    /// top-level space.
    pub async fn depths(&self, ids: Vec<SpaceId>) -> Result<HashMap<SpaceId, usize>> {
        self.store
            .read(move |db| {
                let ancestors = shoal_store::tree::ancestors_among(db, &Among::new(&ids))?;
                Ok((ancestors.into_iter())
                    .map(|(id, above)| (id, above.len()))
                    .collect())
            })
            .await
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
    pub(crate) async fn parent_listed(
        &self,
        daemon: &dyn Daemon,
        parent: Option<&SpaceId>,
    ) -> Result<()> {
        let Some(id) = parent else {
            return Ok(());
        };
        if self.holds_space(&SpaceSelector::id(id)).await? {
            ensure!(
                daemon.hub().listed(id).await,
                "the hub has not listed the parent {id} yet, so the other machine would not \
                 find it; try again once this machine reports to the hub"
            );
        }
        Ok(())
    }

    /// [`Self::parent_listed`] for the parent the space `id` has now.
    pub(crate) async fn own_parent_listed(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<()> {
        let held = id.clone();
        let parent = self.store.read(move |db| parent_id(db, &held)).await?;
        self.parent_listed(daemon, parent.as_ref()).await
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
    pub async fn parent_link(
        &self,
        daemon: &dyn Daemon,
        id: Option<SpaceId>,
    ) -> Result<Option<Parent>> {
        let Some(id) = id else {
            return Ok(None);
        };
        let elsewhere = match self.find_space(&id).await? {
            Some(_) => None,
            None => {
                (daemon.hub().space_elsewhere(&id).await).map(|listed| ListedParent::of(&listed))
            }
        };
        Ok(Some(Parent { id, elsewhere }))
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
    pub fn leaving(db: &Connection, id: &SpaceId) -> Result<Self> {
        let here = shoal_store::tree::space_ref_of(db, id)?;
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
    db: &Connection,
    repository_id: Option<&RepositoryId>,
    space: &SpaceId,
    parent: &SpaceId,
) -> Result<()> {
    let name = ready_parent(db, repository_id, parent)?;
    ensure_not_machine_work(db, parent, &name)?;
    let taken: bool = db.query_row(
        &format!("{} SELECT EXISTS(SELECT 1 FROM taken WHERE id=?2)", taken()),
        [space, parent],
        |row| row.get(0),
    )?;
    ensure!(
        !taken,
        "{name} is below or in the space it would take as a child"
    );
    Ok(())
}

/// Refuses the space `parent`, named `name`, when it lies below the system
/// space: the machine's own work starts no spaces of its own, so none
/// escapes its restrictions, here or on another machine.
fn ensure_not_machine_work(db: &Connection, parent: &SpaceId, name: &str) -> Result<()> {
    let above = shoal_store::tree::ancestors(db, parent)?;
    ensure!(
        !above.iter().any(|space| space.id.is_system()),
        "{name} is the machine's own work, below the system space, which starts no spaces"
    );
    Ok(())
}

/// Refuses a workspace that is not ready.
pub fn ready_parent(
    db: &Connection,
    repository_id: Option<&RepositoryId>,
    parent: &SpaceId,
) -> Result<String> {
    let (name, state) = parent_in_repository(db, repository_id, parent)?;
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
    db: &Connection,
    repository_id: Option<&RepositoryId>,
    parent: &SpaceId,
) -> Result<(String, Option<WorkspaceState>)> {
    let Some(recorded) = db
        .query_row(
            "SELECT spaces.repository_id,spaces.record AS space_record,workspaces.state,
                    spaces.number,spaces.task
                FROM spaces LEFT JOIN workspaces USING(id) WHERE spaces.id=?1",
            [parent],
            ParentRow::read,
        )
        .optional()?
    else {
        bail!("parent space {parent} no longer exists");
    };
    let ParentRow {
        repository,
        name,
        state,
        number,
        task,
    } = recorded;
    if let Some(task) = task {
        return Err(task.refusal(number.unwrap_or_default()));
    }
    ensure!(
        repository.is_none() || repository.as_ref() == repository_id,
        "{name} is in another repository, and only a chat without a repository takes \
         children in other repositories"
    );
    Ok((name, state))
}

/// What [`parent_in_repository`] reads of a parent.
struct ParentRow {
    repository: Option<RepositoryId>,
    name: String,
    state: Option<WorkspaceState>,
    /// None for the system space, which has no number.
    number: Option<SpaceNumber>,
    task: Option<SpaceTask>,
}

impl ParentRow {
    fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            repository: row.get(0)?,
            name: shoal_store::space_records::name(row, "space_record")?.to_string(),
            state: row.get(2)?,
            number: row.get(3)?,
            task: row.get(4)?,
        })
    }
}

/// Makes the space top-level, below space 0, when `parent` is `None`. The
/// link keeps what `parent` names of a parent elsewhere only while this
/// machine has no record of it.
pub fn set_parent(db: &Write<'_>, space: &SpaceId, parent: Option<&Parent>) -> Result<()> {
    let elsewhere = match parent {
        Some(parent)
            if !crate::store::exists(db, "SELECT 1 FROM spaces WHERE id=?1", [&parent.id])? =>
        {
            parent.elsewhere.clone()
        }
        _ => None,
    };
    let record = StoredParent { elsewhere };
    let before = shoal_store::journal::parent_id(db, space)?;
    let after = SpaceId::or_root(parent.map(|parent| &parent.id));
    db.execute(
        "INSERT INTO space_parents(space_id,parent_id,record) VALUES (?1,?2,?3)
            ON CONFLICT(space_id) DO UPDATE SET parent_id=excluded.parent_id,
                record=excluded.record",
        params![space, after, Json::<ParentRecord>::new(record)],
    )?;
    shoal_store::journal::relinked(db, space, before.as_ref())
}

/// Makes the spaces below `parent`, which goes, top-level. Their links name
/// it without a foreign key, since a parent may run on another machine.
pub fn unlink_children(db: &Write<'_>, parent: &SpaceId) -> Result<()> {
    let children: Vec<SpaceId> = db
        .prepare("SELECT space_id FROM space_parents WHERE parent_id=?1")?
        .query_map([parent], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    db.execute(
        "UPDATE space_parents SET parent_id=?2,record=?3 WHERE parent_id=?1",
        params![
            parent,
            SpaceId::root(),
            Json::<ParentRecord>::new(StoredParent::default())
        ],
    )?;
    for child in &children {
        shoal_store::journal::relinked(db, child, Some(parent))?;
    }
    Ok(())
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
    let here = crate::store::exists(db, "SELECT 1 FROM spaces WHERE id=?1", [&parent.id])?;
    if here {
        ensure_parent(db, repository_id, space, &parent.id)?;
    }
    set_parent(db, space, Some(parent))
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
    spaces.sort_by(|a, b| a.name.cmp(&b.name));
    spaces
}

#[cfg(test)]
mod tests;
