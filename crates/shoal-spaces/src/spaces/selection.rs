//! Resolving the space a request names, by its number or ID, over
//! workspaces and chats alike.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::EventCause;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, params};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_store::Read;

use crate::{
    model::{Space, Workspace},
    refusal::Refusal,
    {
        events::{self, EventDetails},
        target_checks::no_worktree,
    },
};
use shoal_protocol::{
    hub::{Member, directory::Listed},
    model::{Located, SpaceTask},
    space_names::SpaceSelector,
};

impl Spaces {
    /// Running or stopped.
    pub async fn space(&self, selector: &SpaceSelector) -> Result<Space> {
        let owned = selector.clone();
        let found = self.store.read(move |db| selected(db, &owned)).await?;
        self.selected_space(selector, found).await
    }

    /// The space `selector` names, a task's included, for a request that
    /// only reads it.
    pub async fn space_with_task(&self, selector: &SpaceSelector) -> Result<Space> {
        let owned = selector.clone();
        let found = self
            .store
            .read(move |db| selected_with_task(db, &owned))
            .await?;
        self.selected_space(selector, found).await
    }

    async fn selected_space(
        &self,
        selector: &SpaceSelector,
        found: Option<SpaceId>,
    ) -> Result<Space> {
        let space = match found {
            // A removal may delete it once it is selected.
            Some(id) => self.find_space(&id).await?,
            None => None,
        };
        match space {
            Some(space) => Ok(space),
            None => Err(self.missing_space(selector).await),
        }
    }

    pub async fn holds_space(&self, selector: &SpaceSelector) -> Result<bool> {
        Ok(self.held_space_id(selector).await?.is_some())
    }

    /// The ID of the space here that `selector` names, if any.
    pub async fn held_space_id(&self, selector: &SpaceSelector) -> Result<Option<SpaceId>> {
        let owned = selector.clone();
        self.store.read(move |db| selected(db, &owned)).await
    }

    /// Another joined machine may have it. A space selected by the ID of a
    /// removed space is said to be removed, with its repository where that
    /// took it, while the journal keeps the removal.
    pub async fn missing_space(&self, selector: &SpaceSelector) -> anyhow::Error {
        let removal = match selector.given_id().cloned() {
            Some(id) => self.store.read(move |db| events::removal(db, &id)).await,
            None => Ok(None),
        };
        let message = match removal {
            Ok(Some(removal)) => removed(&removal),
            Ok(None) if selector.selects_root() => {
                format!("space {selector} stands for the user, and no command takes it as a space")
            }
            Ok(None) if selector.given_id().is_some_and(SpaceId::is_system) => format!(
                "space {selector} is the system space, which holds the machine's own work, and no \
                 command takes it as a space"
            ),
            Ok(None) => format!("no space {selector}"),
            Err(error) => return error,
        };
        Refusal::absent(selector, message).into()
    }

    /// Running or stopped, read in one transaction. None once it is gone.
    pub async fn find_space(&self, id: &SpaceId) -> Result<Option<Space>> {
        let (id, owner, records) = (id.to_owned(), self.root_dir_owner(), self.records.clone());
        let recorded = self
            .store
            .read(move |tx| recorded_space(tx, &*records, &owner, &id))
            .await?;
        Ok(recorded.map(|(space, stored)| crate::spaces::sessions::with_agent(space, stored)))
    }

    pub async fn space_id(&self, selector: Option<&SpaceSelector>) -> Result<Option<SpaceId>> {
        Ok(match selector {
            Some(selector) => Some(self.space(selector).await?.id.clone()),
            None => None,
        })
    }

    pub async fn space_id_anywhere(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<SpaceId> {
        Ok(self.space_anywhere(daemon, selector).await?.id().clone())
    }

    /// One here, else one another joined machine runs, as the hub lists it.
    /// One neither has is refused as absent, and a task's space, here or
    /// there, as [`selected`] refuses it. The daemon's own operations
    /// reach a space through this once the caller's reach was checked. A
    /// request's own target is found with [`Self::locate_space`], among the
    /// spaces its caller sees.
    pub async fn space_anywhere(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Located> {
        let missing = match self.space(selector).await {
            Ok(space) => return Ok(Located::Here(Box::new(space))),
            Err(missing) => missing,
        };
        match daemon.hub().machine_of(selector).await {
            Ok(Some((machine, listed))) => elsewhere(machine, listed),
            _ => Err(missing),
        }
    }

    pub async fn space_by_id(&self, id: &SpaceId) -> Result<Space> {
        match self.find_space(id).await? {
            Some(space) => Ok(space),
            None => Err(self.missing_space(&SpaceSelector::id(id)).await),
        }
    }

    /// Never reads `id` as a name. Refuses a space without a worktree as
    /// [`Self::workspace`] does, and a removed workspace as [`Self::space`]
    /// does.
    pub async fn workspace_by_id(&self, id: &SpaceId) -> Result<Workspace> {
        (self.space_by_id(id).await?.into_workspace()).map_err(|chat| no_worktree(&chat))
    }

    pub async fn space_exists(&self, id: &SpaceId) -> Result<bool> {
        let id = id.to_owned();
        self.store
            .read(move |db| crate::store::exists(db, "SELECT 1 FROM spaces WHERE id=?1", [id]))
            .await
    }

    /// Refuses a space without a worktree.
    pub async fn workspace(&self, selector: &SpaceSelector) -> Result<Workspace> {
        (self.space(selector).await?.into_workspace()).map_err(|chat| no_worktree(&chat))
    }
}

/// The space `id` with the agents its records name, its worktree's details
/// read where it has one. `owner` owns the `root_dir` of a space without a
/// repository.
fn recorded_space(
    db: &Read<'_>,
    records: &dyn crate::daemon::Records,
    owner: &std::path::Path,
    id: &SpaceId,
) -> Result<Option<(Space, super::sessions::StoredAgents)>> {
    let space = match crate::workspace::recorded_workspace(db, records, id)? {
        Some(workspace) => Some(Space::from(workspace)),
        None => crate::chats::recorded_chat(db, records, owner, id)?,
    };
    let Some(space) = space else {
        return Ok(None);
    };
    let stored = super::sessions::stored_agents(db, records, &space.id)?;
    Ok(Some((space, stored)))
}

fn removed(removal: &EventDetails) -> String {
    let (id, name) = (&removal.space_id, &removal.name);
    match (removal.cause, &removal.repository_id) {
        (Some(EventCause::Repository), Some(repository)) => {
            format!("space {id} ({name}) was removed with its repository {repository}")
        }
        _ => format!("space {id} ({name}) was removed"),
    }
}

/// The ID of the space `selector` names, while it exists. It never names
/// a built-in space, and refuses a task's space, which only a request that
/// reads it takes, through [`selected_with_task`].
pub fn selected(db: &Connection, selector: &SpaceSelector) -> Result<Option<SpaceId>> {
    match found(db, selector)? {
        Some(Found {
            number,
            task: Some(task),
            ..
        }) => Err(task.refusal(number)),
        found => Ok(found.map(|found| found.id)),
    }
}

/// The ID of the space `selector` names, a task's included.
pub fn selected_with_task(db: &Connection, selector: &SpaceSelector) -> Result<Option<SpaceId>> {
    Ok(found(db, selector)?.map(|found| found.id))
}

/// A space a selector names, with its task.
pub(crate) struct Found {
    pub id: SpaceId,
    pub number: SpaceNumber,
    pub task: Option<SpaceTask>,
}

pub(crate) fn found(db: &Connection, selector: &SpaceSelector) -> Result<Option<Found>> {
    let (id, number) = match selector {
        SpaceSelector::Number(number) => (None, Some(*number)),
        SpaceSelector::Id(id) => (Some(id), None),
        SpaceSelector::Previous => (None, None),
    };
    Ok(db
        .query_row(
            &format!(
                "SELECT id,number,task FROM spaces WHERE (id=?1 OR number=?2) AND NOT {} LIMIT 1",
                shoal_store::spaces::built_in("id")
            ),
            params![id, number],
            |row| {
                Ok(Found {
                    id: row.get(0)?,
                    number: row.get(1)?,
                    task: row.get(2)?,
                })
            },
        )
        .optional()?)
}

/// Another machine's space `listed`, which `machine` runs, unless it is a
/// task's, which stays on its machine.
fn elsewhere(machine: Member, listed: Listed) -> Result<Located> {
    if let Some(task) = listed.space.task {
        return Err(task.refusal(listed.space.number));
    }
    Ok(Located::Elsewhere {
        space: Box::new(listed),
        machine: Box::new(machine),
    })
}

#[cfg(test)]
mod tests;
