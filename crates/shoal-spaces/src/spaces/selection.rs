//! Resolving the space a request names, by its number or ID, over
//! workspaces and chats alike.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::EventCause;
use anyhow::{Context as _, Result, ensure};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_store::{Read, State};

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
        let found = selected_reaching_jobs(&self.store.state(), &*self.records, selector)?;
        self.selected_space(selector, found).await
    }

    /// The space `selector` names, a task's included, for a request that
    /// only reads it.
    pub async fn space_with_task(&self, selector: &SpaceSelector) -> Result<Space> {
        let found = selected_with_task(&self.store.state(), selector);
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
        selected_reaching_jobs(&self.store.state(), &*self.records, selector)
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
            Ok(None) if matches!(selector, SpaceSelector::Current(_)) => format!(
                "`{selector}` reached the daemon unresolved: the command names a space by its \
                 number instead"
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
        let here = self.space(selector).await;
        here_else_listed(daemon, selector, here, elsewhere).await
    }

    /// The space `selector` names here, else on another joined machine, a
    /// task's included, for the queue entry that names it.
    pub async fn space_with_task_anywhere(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Located> {
        let here = self.space_with_task(selector).await;
        here_else_listed(daemon, selector, here, with_task_elsewhere).await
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

    /// The worktree `worktree` as the space `id` acts in it, whether or not
    /// the space's agent works there.
    pub async fn workspace_in(
        &self,
        id: &SpaceId,
        worktree: &shoal_ids::worktree_ids::WorktreeId,
    ) -> Result<Workspace> {
        let (id, worktree, records) = (id.to_owned(), worktree.to_owned(), self.records.clone());
        let found = self
            .store
            .read(move |db| crate::workspace::recorded_workspace_in(db, &*records, &id, &worktree));
        found
            .await?
            .context("the worktree or the space acting in it went")
    }

    /// The worktree `worktree` as the space `id` reaches it through its
    /// write access, whether or not the space works there. Refuses a
    /// worktree the space only reads or cannot reach, since changing a
    /// worktree needs write access to it.
    pub async fn written_workspace(
        &self,
        id: &SpaceId,
        worktree: &shoal_ids::worktree_ids::WorktreeId,
    ) -> Result<Workspace> {
        let writes = crate::accesses::records::accessors(&self.store.state(), worktree)
            .into_iter()
            .any(|access| access.space == *id && access.access == crate::model::Access::Write);
        ensure!(
            writes,
            "{id} does not write worktree {worktree}; only a space with write access to a worktree runs there"
        );
        self.workspace_in(id, worktree).await
    }

    /// The workspace `selector` names, or, when given, `worktree` as that
    /// space reaches it through its write access.
    pub async fn workspace_at(
        &self,
        selector: &SpaceSelector,
        worktree: Option<&shoal_ids::worktree_ids::WorktreeId>,
    ) -> Result<Workspace> {
        let Some(worktree) = worktree else {
            return self.workspace(selector).await;
        };
        let space = self.space(selector).await?;
        self.written_workspace(&space.id, worktree).await
    }

    /// Who sets up the worktree `found`, as `caller` asks, which
    /// [`crate::accesses::records::setting_up`] decides. Refuses a worktree
    /// no space writes.
    pub async fn worktree_setup(
        &self,
        found: &shoal_protocol::model::WorktreeRef,
        caller: Option<&SpaceId>,
    ) -> Result<shoal_protocol::model::WorktreeSetup> {
        let (space, worktree) = {
            let state = self.store.state();
            let space = crate::accesses::records::setting_up(&state, &found.id, caller)
                .with_context(|| {
                    format!("no space writes {}, so none sets it up", found.label())
                })?;
            let own = shoal_store::spaces::worktree_of(&state, &space);
            let named = (own.as_ref() != Some(&found.id)).then(|| found.id.clone());
            (space, named)
        };
        Ok(shoal_protocol::model::WorktreeSetup {
            workspace: Box::new(self.written_workspace(&space, &found.id).await?),
            worktree,
        })
    }

    /// `workspace` read again: its worktree as its space acts there.
    pub async fn reread(&self, workspace: &Workspace) -> Result<Workspace> {
        self.workspace_in(&workspace.id, &workspace.repository.worktree.id)
            .await
    }

    pub async fn space_exists(&self, id: &SpaceId) -> Result<bool> {
        Ok(shoal_store::spaces::exists(&self.store.state(), id))
    }

    /// Refuses a space without a worktree.
    pub async fn workspace(&self, selector: &SpaceSelector) -> Result<Workspace> {
        (self.space(selector).await?.into_workspace()).map_err(|chat| no_worktree(&chat))
    }
}

/// The space `id` with the agents its records name, its worktree's details
/// read where it has one. `owner` owns the `root_dir` of a space without a
/// repository.
pub(crate) fn recorded_space(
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
    let stored = super::sessions::stored_agents(db.state(), records, &space.id)?;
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
pub fn selected(state: &State, selector: &SpaceSelector) -> Result<Option<SpaceId>> {
    match found(state, selector) {
        Some(Found {
            number,
            task: Some(task),
            ..
        }) => Err(task.refusal(number)),
        found => Ok(found.map(|found| found.id)),
    }
}

/// The ID of the space `selector` names, as [`selected`] reads it, or the
/// task space a claimed CI job runs in, which only the requests the request
/// gate lets reach a running job act on.
pub(crate) fn selected_reaching_jobs(
    state: &State,
    records: &dyn crate::daemon::Records,
    selector: &SpaceSelector,
) -> Result<Option<SpaceId>> {
    match found(state, selector) {
        Some(Found {
            id, task: Some(_), ..
        }) if records.jobs().claimed_spaces(state).contains(&id) => Ok(Some(id)),
        _ => selected(state, selector),
    }
}

/// The ID of the space `selector` names, a task's included.
pub fn selected_with_task(state: &State, selector: &SpaceSelector) -> Option<SpaceId> {
    found(state, selector).map(|found| found.id)
}

/// A space a selector names, with its task.
pub(crate) struct Found {
    pub id: SpaceId,
    pub number: SpaceNumber,
    pub task: Option<SpaceTask>,
}

pub(crate) fn found(state: &State, selector: &SpaceSelector) -> Option<Found> {
    let space = match selector {
        SpaceSelector::Number(number) => shoal_store::spaces::with_number(state, *number),
        SpaceSelector::Id(id) => shoal_store::spaces::space(state, id),
        SpaceSelector::Previous | SpaceSelector::Current(_) => None,
    };
    let space = space.filter(|space| !space.id.is_built_in())?;
    Some(Found {
        id: space.id.clone(),
        number: space.number?,
        task: space.task,
    })
}

/// The space `here` holds, else the one the hub lists on another machine
/// as `there` takes it, else why `here` holds none.
async fn here_else_listed(
    daemon: &dyn Daemon,
    selector: &SpaceSelector,
    here: Result<Space>,
    there: fn(Member, Listed) -> Result<Located>,
) -> Result<Located> {
    let missing = match here {
        Ok(space) => return Ok(Located::Here(Box::new(space))),
        Err(missing) => missing,
    };
    match daemon.hub().machine_of(selector).await {
        Ok(Some((machine, listed))) => there(machine, listed),
        _ => Err(missing),
    }
}

/// Another machine's space `listed`, which `machine` runs, unless it is a
/// task's, which stays on its machine.
fn elsewhere(machine: Member, listed: Listed) -> Result<Located> {
    if let Some(task) = listed.space.task {
        return Err(task.refusal(listed.space.number));
    }
    with_task_elsewhere(machine, listed)
}

fn with_task_elsewhere(machine: Member, listed: Listed) -> Result<Located> {
    Ok(Located::Elsewhere {
        space: Box::new(listed),
        machine: Box::new(machine),
    })
}

#[cfg(test)]
mod tests;
