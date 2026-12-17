use crate::{Coordination, daemon::Daemon};
use anyhow::{Context, Result, ensure};
use shoal_daemon_base::callers::reach::{Need, Question, Target, Verdict};
use shoal_daemon_base::permitted_actions::Action;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::approvals::OutsideReach;
use std::collections::{HashMap, HashSet};

use super::{Caller, Requester, unreached};
use crate::{
    config::permissions::PermissionKey,
    item_numbers::ItemNumber,
    model::{QueueEntry, QueuedJob, Repository, RunningAgent, Space},
    protocol::operations::WorkspaceStart,
    repository::Selector,
    state::QueueKind,
};
use shoal_protocol::{
    approvals::ApprovalRequest, hub::directory::HubView, space_names::SpaceSelector,
};

impl Coordination {
    pub async fn parent_below(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        parent: &mut Option<SpaceSelector>,
    ) -> Result<()> {
        match parent {
            Some(named) => self.reached_parent(daemon, caller, named).await,
            None => {
                *parent = Some(SpaceSelector::id(&caller.space_id));
                Ok(())
            }
        }
    }

    pub async fn reached_parent(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        named: &mut SpaceSelector,
    ) -> Result<()> {
        let id = match named.selects_root() {
            true => self.reached_root(daemon, caller).await?,
            false => (self.reached_space(daemon, caller, named, Need::Control)).await?,
        };
        *named = SpaceSelector::id(&id);
        Ok(())
    }

    async fn reached_root(&self, daemon: &dyn Daemon, caller: &Caller) -> Result<SpaceId> {
        let root = SpaceId::root();
        match self
            .reaches(daemon, caller, &root, Question::Control)
            .await?
        {
            true => Ok(root),
            false => Err(self
                .outside_scope(daemon, caller, &root, unreached(&0), Question::Control)
                .await?),
        }
    }

    pub async fn reached_space(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        named: &SpaceSelector,
        need: Need,
    ) -> Result<SpaceId> {
        if caller.names_vouched_own(named) {
            let verdict = need.settled(&Target::own()).unwrap_or(Verdict::Yes);
            (self.enforce_verdict(daemon, &caller.space_id, named, verdict)).await?;
            return Ok(caller.space_id.clone());
        }
        let id = daemon.spaces().space_anywhere(named).await?.id().clone();
        match daemon.spaces().find_space(&id).await? {
            Some(space) => {
                let verdict = self.meets(daemon, caller, &id, need).await?;
                (self.enforce_verdict(daemon, &id, &space.label(), verdict)).await?
            }
            None => {
                let verdict = self.meets_elsewhere(daemon, caller, &id, need).await?;
                (self.enforce_verdict(daemon, &id, named, verdict)).await?
            }
        }
        Ok(id)
    }

    pub async fn copy_within(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        source: &mut crate::protocol::CopySource,
    ) -> Result<()> {
        let workspace = daemon.spaces().workspace(&source.workspace).await.context(
            "workspace processes copy only existing workspaces; ask the user to start from a removed workspace's checkpoint",
        )?;
        if !self
            .reaches(daemon, caller, &workspace.id, Question::Control)
            .await?
        {
            let refusal = "workspace processes copy only their own workspace and those below it";
            let refused = self.outside_scope(
                daemon,
                caller,
                &workspace.id,
                refusal.to_owned(),
                Question::Control,
            );
            return Err(refused.await?);
        }
        source.workspace = SpaceSelector::id(&workspace.id);
        Ok(())
    }

    pub async fn visible_repositories(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
    ) -> Result<Vec<Repository>> {
        let mut repositories = daemon.repositories().repositories().await?;
        if let Some(own) = self.caller_repository(caller).await? {
            repositories.retain(|repository| repository.id == own);
        }
        Ok(repositories)
    }

    pub async fn visible_repositories_elsewhere(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
    ) -> Result<Option<HubView>> {
        let Some(mut view) = daemon.hub().repositories_view().await? else {
            return Ok(None);
        };
        // The view's pool is for the queue's listing; a scoped caller reaches
        // pooled spaces only through the directory, by its scope.
        view.directory.pooled.clear();
        if let Some(own) = self.caller_repository(caller).await? {
            let own = daemon.repositories().repository(own.into()).await?;
            let origin = shoal_git::origins().identity_in_time(&own.source).await;
            (view.directory.repositories)
                .retain(|listed| origin.is_some() && listed.repository.repository.origin == origin);
        }
        Ok(Some(view))
    }

    pub async fn caller_repository(&self, caller: &Caller) -> Result<Option<RepositoryId>> {
        let id = caller.space_id.clone();
        let recorded = (self.store)
            .read(move |db| {
                let named = shoal_store::spaces::named(db.state(), &id);
                Ok(named.map(|named| named.repository))
            })
            .await?;
        recorded.with_context(|| format!("no recorded space: {}", caller.space_id))
    }

    /// A hold the user places after that still refuses the removal.
    pub async fn releases_user_holds(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
    ) -> Result<bool> {
        if caller.removes_over_holds() {
            return Ok(true);
        }
        (self.authorize_held_removal(daemon, caller, selector, true)).await
    }

    /// A removal that `takes` the holds uses up its approval, and a check
    /// before one asks for it but leaves it.
    pub async fn authorize_held_removal(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        takes: bool,
    ) -> Result<bool> {
        let space = daemon.spaces().space(selector).await?;
        if !self.user_holds_below(daemon, &space.id).await? {
            return Ok(false);
        }
        self.authorize_taking_holds(daemon, caller, &space, takes)
            .await?;
        Ok(true)
    }

    pub async fn authorize_taking_holds(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: &crate::model::Space,
        takes: bool,
    ) -> Result<()> {
        // A name may repeat, so the space's ID binds the approval.
        let removal = format!("remove {} ({}), which the user holds", space.name, space.id);
        let action = Action {
            repository: space.repository_id().cloned(),
            ..Action::new(PermissionKey::UserHolds, removal)
        };
        match takes {
            true => self.authorize_action(daemon, caller, action).await?,
            false => self.check_action(daemon, caller, action).await?,
        }
        Ok(())
    }

    async fn user_holds_below(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        for id in self.subtree(id).await? {
            if daemon.holds().user_holds(&id).await? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Only the stored routing counts; the decision rechecks it with its
    /// grant.
    pub async fn routed_approval(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ItemNumber,
    ) -> Result<ApprovalRequest> {
        let request = self.show_approval(number).await?;
        ensure!(
            self.decides_approval(daemon, caller, &request).await?,
            "workspace processes decide only the approval requests routed to them, or of the spaces below as their decide permission allows; ask the user to run this command"
        );
        Ok(request)
    }

    /// The caller's own subtree comes first, since scoped commands without a
    /// target act on the first one. A read space removed since its relation
    /// was read is left out, as its removal ends the relation.
    pub async fn visible_spaces(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        need: Need,
    ) -> Result<Vec<Space>> {
        let reach = self.reach(daemon, caller, need).await?;
        let mut spaces = daemon.spaces().spaces_within(None).await?;
        if !reach.every_space() {
            let jobs = job_spaces(daemon, |run| reach.takes(run)).await?;
            spaces.retain(|space| reach.takes(&space.id) || jobs.contains(&space.id));
        }
        own_subtree_first(&mut spaces, &caller.space_id);
        Ok(spaces)
    }

    pub async fn visible_space_ids(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        need: Need,
    ) -> Result<Option<HashSet<SpaceId>>> {
        let reach = self.reach(daemon, caller, need).await?;
        let Some(within) = &reach.within else {
            return Ok(None);
        };
        let mut ids: HashSet<SpaceId> = (within.iter())
            .chain(&reach.read_worktrees)
            .filter(|id| reach.takes(id))
            .cloned()
            .collect();
        let jobs = job_spaces(daemon, |run| ids.contains(run)).await?;
        ids.extend(jobs);
        Ok(Some(ids))
    }

    pub async fn visible_agents(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        mut agents: Vec<RunningAgent>,
    ) -> Result<Vec<RunningAgent>> {
        let below = self.reach(daemon, caller, Need::Below).await?;
        agents.retain(|agent| below.takes(&agent.space_id));
        Ok(agents)
    }

    pub async fn spaces_below(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        mut spaces: Vec<Space>,
    ) -> Result<Vec<Space>> {
        let below = self.reach(daemon, caller, Need::Below).await?;
        spaces.retain(|space| below.takes(&space.id));
        Ok(spaces)
    }

    /// All of it, since positions, limits and what holds an entry back are
    /// machine-wide.
    pub async fn visible_queue(&self, daemon: &dyn Daemon) -> Result<Vec<QueueEntry>> {
        daemon.queue().queue_entries().await
    }

    pub async fn reachable_queue(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
    ) -> Result<Vec<QueueEntry>> {
        let mut entries = daemon.queue().queue_entries().await?;
        entries.retain(|entry| own_space_allows(entry, &caller.space_id));
        let reach = self.reach(daemon, caller, Need::Control).await?;
        let Some(reached) = reach.within else {
            return Ok(entries);
        };
        let parents = daemon.queue().launch_parents(&entries);
        entries
            .retain(|entry| reached_through(entry, &parents).any(|space| reached.contains(space)));
        Ok(entries)
    }

    pub async fn ensure_entry_reached(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &QueueEntryId,
    ) -> Result<()> {
        self.reached_entry(daemon, caller, id).await.map(drop)
    }

    pub async fn reached_entry(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &QueueEntryId,
    ) -> Result<QueueEntry> {
        let reachable = self.reachable_queue(daemon, caller).await?;
        (reachable.into_iter())
            .find(|entry| entry.id == *id)
            .with_context(|| format!("queue entry {id} is outside this space's scope"))
    }

    pub async fn ensure_job_reached(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        job: &QueuedJob,
    ) -> Result<()> {
        let reach = self.reach(daemon, caller, Need::Control).await?;
        let Some(reached) = reach.within else {
            return Ok(());
        };
        let name = &job.job.name;
        ensure!(
            job.space_ids.iter().any(|space| reached.contains(space)),
            "the CI job {name} is outside this space's scope"
        );
        Ok(())
    }

    /// The caller could cancel the launch and queue it again, whoever queued
    /// it.
    pub async fn ensure_own_launch(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &QueueEntryId,
        start: &WorkspaceStart,
    ) -> Result<()> {
        let entry = (self.reachable_queue(daemon, caller).await?.into_iter())
            .find(|entry| entry.id == *id)
            .with_context(|| format!("queue entry {id} is outside this space's scope"))?;
        let own = match start {
            WorkspaceStart::Workspace(workspace) if entry.kind == QueueKind::Launch => {
                entry.space_id.as_ref() == Some(&daemon.spaces().space(workspace).await?.id)
            }
            _ => false,
        };
        ensure!(own, "queue entry {id} is another launch's");
        Ok(())
    }

    pub async fn ensure_started_launch_reached(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        entry: &QueueEntryId,
    ) -> Result<()> {
        let Some(started) = daemon.queue().started_launch(entry).await? else {
            return Ok(());
        };
        let space = daemon.spaces().space(&SpaceSelector::id(&started)).await?;
        self.ensure_reaches(daemon, caller, &space, Question::Control)
            .await
    }

    pub async fn confine_workspace_start(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        parent: &mut Option<SpaceSelector>,
        start: &mut crate::protocol::operations::WorkspaceStart,
    ) -> Result<()> {
        use crate::protocol::operations::WorkspaceStart;
        let source = self.confine_workspace_source(daemon, caller, start).await;
        let placed = match start {
            WorkspaceStart::Workspace(_) => Ok(()),
            _ => self.parent_below(daemon, caller, parent).await,
        };
        OutsideReach::together([source, placed])
    }

    pub async fn confine_workspace_source(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        start: &mut crate::protocol::operations::WorkspaceStart,
    ) -> Result<()> {
        use crate::protocol::operations::WorkspaceStart;
        match start {
            WorkspaceStart::Workspace(workspace) => {
                self.confine(daemon, caller, workspace, Need::Below).await
            }
            WorkspaceStart::Copy { source, .. } => self.copy_within(daemon, caller, source).await,
            _ => Ok(()),
        }
    }

    pub async fn worker_target<'a>(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        workspace: &'a mut SpaceSelector,
        mode: Option<&crate::config::modes::ModeName>,
        given: &crate::config::permissions::PermissionsConfig,
    ) -> Result<&'a mut SpaceSelector> {
        let mode = mode
            .cloned()
            .unwrap_or(crate::config::modes::ModeName::DEFAULT);
        self.confine(daemon, caller, workspace, Need::Below).await?;
        (self.ensure_agent_held(daemon, caller, workspace, &mode, given)).await?;
        Ok(workspace)
    }

    pub async fn own_repository(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        repository: &Selector,
        refusal: &str,
    ) -> Result<Selector> {
        let selected = daemon
            .repositories()
            .repository(repository.clone())
            .await?
            .id;
        let own = self.caller_repository(caller).await?;
        ensure!(own.is_none_or(|own| own == selected), "{refusal}");
        Ok(selected.into())
    }
}

/// The task spaces themselves sit below the system space, which no scope
/// reaches.
async fn job_spaces(daemon: &dyn Daemon, seen: impl Fn(&SpaceId) -> bool) -> Result<Vec<SpaceId>> {
    let entries = daemon.queue().queue_entries().await?.into_iter();
    Ok(entries
        .filter(|entry| (entry.job.iter().flat_map(|job| &job.space_ids)).any(&seen))
        .filter_map(|entry| entry.space().cloned())
        .collect())
}

/// Its own agent's launches and restores are for the spaces above it, as a
/// stopped agent restores only from there.
fn own_space_allows(entry: &QueueEntry, own: &SpaceId) -> bool {
    entry.kind == QueueKind::Command || entry.space() != Some(own)
}

fn reached_through<'a>(
    entry: &'a QueueEntry,
    parents: &'a HashMap<QueueEntryId, SpaceId>,
) -> impl Iterator<Item = &'a SpaceId> {
    // A job's own space sits below the system space, which no scope
    // reaches, so its entry is reached through the spaces its run is for.
    let spaces: Vec<&SpaceId> = match (&entry.job, entry.space()) {
        (Some(job), _) => job.space_ids.iter().collect(),
        (None, Some(space)) => vec![space],
        (None, None) => parents.get(&entry.id).into_iter().collect(),
    };
    spaces.into_iter()
}

pub fn own_subtree_first(spaces: &mut [Space], own: &SpaceId) {
    let parents: HashMap<SpaceId, SpaceId> = (spaces.iter())
        .filter_map(|space| Some((space.id.clone(), space.parent.as_ref()?.id.clone())))
        .collect();
    let rank = |id: &SpaceId| match (id == own, below(&parents, id, own)) {
        (true, _) => 0,
        (false, true) => 1,
        (false, false) => 2,
    };
    spaces.sort_by_cached_key(|space| rank(&space.id));
}

/// A tree has no more levels than spaces, which bounds a cycle.
fn below(parents: &HashMap<SpaceId, SpaceId>, id: &SpaceId, own: &SpaceId) -> bool {
    let mut above = parents.get(id);
    for _ in 0..=parents.len() {
        match above {
            Some(parent) if parent == own => return true,
            Some(parent) => above = parents.get(parent),
            None => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests;
