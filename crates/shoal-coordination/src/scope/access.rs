//! The named checks and views that confine a scoped caller to what its
//! scope allows.
use crate::{Coordination, daemon::Daemon};
use anyhow::{Context, Result, ensure};
use shoal_daemon_base::callers::reach::Question;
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

/// Why a scoped caller cannot start the worker of a workspace outside its
/// tree.
const WORKER_REFUSAL: &str =
    "workspace processes can start agents only in the workspaces below theirs";

impl Coordination {
    /// Put a space `caller` starts below the space `parent` names, which
    /// its scope must reach, else below its own space. Below space 0, which
    /// the user's own scope reaches, it is a top-level space.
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

    /// Name by ID the space `named`, which `caller`'s scope must reach, as
    /// the parent a space goes below: space 0, one here, or one another
    /// joined machine runs.
    pub async fn reached_parent(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        named: &mut SpaceSelector,
    ) -> Result<()> {
        let id = match named.selects_root() {
            true => self.reached_root(daemon, caller).await?,
            false => (self.reached_space(daemon, caller, named, Question::Control)).await?,
        };
        *named = SpaceSelector::id(&id);
        Ok(())
    }

    /// The ID of space 0, which `caller`'s scope must reach.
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

    /// The ID of the space `named`, for which `caller` must answer yes to
    /// `question`: one here, or one another joined machine runs, as the hub
    /// lists the tree.
    pub async fn reached_space(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        named: &SpaceSelector,
        question: Question,
    ) -> Result<SpaceId> {
        if caller.names_vouched_own(named) {
            return Ok(caller.space_id.clone());
        }
        let id = daemon.spaces().space_anywhere(named).await?.id().clone();
        match daemon.spaces().find_space(&id).await? {
            Some(space) => {
                self.ensure_reaches(daemon, caller, &space, question)
                    .await?
            }
            None if daemon
                .hub()
                .reaches_elsewhere(caller, &id, question)
                .await? => {}
            None => {
                return Err(self
                    .outside_scope(daemon, caller, &id, unreached(named), question)
                    .await?);
            }
        }
        Ok(id)
    }

    /// Confine a copy `caller` starts to the workspaces its scope reaches,
    /// live ones only, naming the copied one by ID from then on.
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

    /// The repositories `caller` may see: its own space's, or all of them
    /// for space 0 and a chat without a repository.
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

    /// The other joined machines' repositories `caller` sees, with the
    /// hub's machines: every one, or as it sees only its own repository
    /// here, those of its own repository's origin, none while that origin
    /// cannot be read in time; none on a machine in no hub.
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

    /// The repository of the caller's own space, one of this machine's;
    /// none for space 0 and a chat without one.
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

    /// `space`, which must be the caller's own; `refusal` says why
    /// another is refused.
    pub async fn own_workspace<'a>(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: &'a mut SpaceSelector,
        refusal: &str,
    ) -> Result<&'a mut SpaceSelector> {
        if !caller.names_vouched_own(space) {
            ensure!(
                daemon.spaces().space(space).await?.id == caller.space_id,
                "{refusal}"
            );
        }
        Ok(space)
    }

    /// `space`, which must not be the caller's own. It checks nothing else:
    /// the caller confines it to the spaces its scope reaches, as
    /// [`Self::stopped_below`] does. `refusal` says why the caller's own is
    /// refused.
    pub async fn workspace_below<'a>(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: &'a mut SpaceSelector,
        refusal: &str,
    ) -> Result<&'a mut SpaceSelector> {
        ensure!(
            daemon.spaces().space(space).await?.id != caller.space_id,
            "{refusal}"
        );
        Ok(space)
    }

    /// `space`, which must be one the caller's scope reaches other than its
    /// own, whose stopped agent the caller restores, whoever stopped it.
    pub async fn stopped_below<'a>(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: &'a mut SpaceSelector,
    ) -> Result<&'a mut SpaceSelector> {
        const REFUSAL: &str =
            "scoped processes restore the agents of the spaces below their own, not their own";
        let space = self.workspace_below(daemon, caller, space, REFUSAL).await?;
        self.ensure_reaches(
            daemon,
            caller,
            &daemon.spaces().space(space).await?,
            Question::Control,
        )
        .await?;
        Ok(space)
    }

    /// Whether removing the space `selector` names at `caller`'s request
    /// releases the user's holds of it and of the spaces below it: the
    /// user's own request always does, and a scoped caller's once its
    /// `user_holds` permission lets it take the holds there are. A hold the
    /// user places after that still refuses the removal.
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

    /// Let `caller` remove the space `selector` names, releasing the user's
    /// holds of it and of the spaces below it, as its `user_holds`
    /// permission allows: a removal that `takes` the holds uses up its
    /// approval, and a check before one asks for it but leaves it. Returns
    /// whether the user holds any of them, which only a removal this
    /// authorized releases.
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

    /// Let `caller` take the user's holds of `space`, or with `takes` false
    /// check that it may, as its `user_holds` permission allows.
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

    /// Whether the user holds the space `id` or one below it.
    async fn user_holds_below(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        for id in self.subtree(id).await? {
            if daemon.holds().user_holds(&id).await? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Approval request `number`, which must be routed to the caller to
    /// decide, or one its `decide` permission lets it decide as the user
    /// does. Only the stored routing counts; the decision rechecks it with
    /// its grant.
    pub async fn routed_approval(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ItemNumber,
    ) -> Result<ApprovalRequest> {
        let request = self.show_approval(number).await?;
        ensure!(
            request.decider.as_ref() == Some(&caller.space_id)
                || self.decides_as_user(daemon, caller, &request).await?,
            "workspace processes decide only the approval requests routed to them, or of the spaces below as their decide permission allows; ask the user to run this command"
        );
        Ok(request)
    }

    /// The spaces for which `caller` answers yes to `question`, running or
    /// stopped: those below the space whose subtree it takes for the
    /// question, its own first, since scoped commands without a target act
    /// on the first one, then the spaces an approval of its command let it
    /// take, and last the spaces whose worktrees its space reads and the
    /// task spaces of the CI jobs it reaches; every space where it takes
    /// every space. A read space removed since its relation was read is
    /// left out, as its removal ends the relation.
    pub async fn visible_spaces(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        question: Question,
    ) -> Result<Vec<Space>> {
        let root = self.reach_root(daemon, caller, question).await?;
        let mut spaces = daemon.spaces().spaces_within(root.as_ref()).await?;
        if let Some(root) = &root {
            for granted in caller.granted_roots(question) {
                spaces.extend(daemon.spaces().spaces_within(Some(granted)).await?);
            }
            let reads = daemon.spaces().read_spaces(root).await?;
            let jobs = reached_job_spaces(daemon, &spaces).await?;
            for id in reads.into_iter().chain(jobs) {
                if !spaces.iter().any(|space| space.id == id)
                    && let Some(space) = daemon.spaces().find_space(&id).await?
                {
                    spaces.push(space);
                }
            }
        }
        own_subtree_first(&mut spaces, &caller.space_id);
        Ok(spaces)
    }

    /// The IDs of the spaces [`Self::visible_spaces`] gives, read without
    /// the spaces' records; none where `caller` takes every space.
    pub async fn visible_space_ids(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        question: Question,
    ) -> Result<Option<HashSet<SpaceId>>> {
        let Some(root) = self.reach_root(daemon, caller, question).await? else {
            return Ok(None);
        };
        let reached = self.reached_spaces(daemon, caller, question).await?;
        let mut ids: HashSet<SpaceId> = reached.unwrap_or_default().into_iter().collect();
        ids.extend(daemon.spaces().read_spaces(&root).await?);
        let entries = daemon.queue().queue_entries().await?;
        let jobs = (entries.iter())
            .filter(|entry| {
                (entry.job.iter().flat_map(|job| &job.space_ids)).any(|run| ids.contains(run))
            })
            .filter_map(|entry| entry.space().cloned())
            .collect::<Vec<_>>();
        ids.extend(jobs);
        Ok(Some(ids))
    }

    /// The `agents` `caller` may restart: those of the spaces its scope
    /// reaches but its own.
    pub async fn visible_agents(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        mut agents: Vec<RunningAgent>,
    ) -> Result<Vec<RunningAgent>> {
        let below = self.below_in_reach(daemon, caller).await?;
        agents.retain(|agent| below(&agent.space_id));
        Ok(agents)
    }

    /// The `spaces` `caller` may stop: those its scope reaches but its own.
    pub async fn spaces_below(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        mut spaces: Vec<Space>,
    ) -> Result<Vec<Space>> {
        let below = self.below_in_reach(daemon, caller).await?;
        spaces.retain(|space| below(&space.id));
        Ok(spaces)
    }

    /// Whether `caller`'s scope reaches a space other than its own, as a
    /// test of space IDs.
    async fn below_in_reach<'a>(
        &self,
        daemon: &dyn Daemon,
        caller: &'a Caller,
    ) -> Result<impl Fn(&SpaceId) -> bool + 'a> {
        let reached = self
            .reached_spaces(daemon, caller, Question::Control)
            .await?;
        Ok(move |space: &SpaceId| {
            space != &caller.space_id
                && (reached.as_ref()).is_none_or(|reached| reached.contains(space))
        })
    }

    /// The agent queue every caller sees: all of it, since positions,
    /// limits and what holds an entry back are machine-wide.
    pub async fn visible_queue(&self, daemon: &dyn Daemon) -> Result<Vec<QueueEntry>> {
        daemon.queue().queue_entries().await
    }

    /// The agent queue entries `caller` may act on: those its scope reaches,
    /// as [`own_space_allows`] confines those of its own space. An entry
    /// without a space of its own is reached through the spaces it is for:
    /// a CI job through the spaces its run is for, a launch of a new space
    /// through its parent.
    pub async fn reachable_queue(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
    ) -> Result<Vec<QueueEntry>> {
        let mut entries = daemon.queue().queue_entries().await?;
        entries.retain(|entry| own_space_allows(entry, &caller.space_id));
        let Some(reached) = self
            .reached_spaces(daemon, caller, Question::Control)
            .await?
        else {
            return Ok(entries);
        };
        let parents = daemon.queue().launch_parents(&entries);
        entries
            .retain(|entry| reached_through(entry, &parents).any(|space| reached.contains(space)));
        Ok(entries)
    }

    /// Refuse the queue entry `id` unless `caller` may act on it, as
    /// [`Self::reachable_queue`] says, such as a launch it starts itself.
    pub async fn ensure_entry_reached(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &QueueEntryId,
    ) -> Result<()> {
        self.reached_entry(daemon, caller, id).await.map(drop)
    }

    /// The queue entry `id`, refused unless `caller` may act on it, as
    /// [`Self::ensure_entry_reached`] refuses it.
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

    /// Refuse the CI job `job`, which waits in the hub's pool, unless
    /// `caller`'s scope reaches a space its run is for, as it reaches the
    /// job's entry once queued here.
    pub async fn ensure_job_reached(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        job: &QueuedJob,
    ) -> Result<()> {
        let Some(reached) = self
            .reached_spaces(daemon, caller, Question::Control)
            .await?
        else {
            return Ok(());
        };
        let name = &job.job.name;
        ensure!(
            job.space_ids.iter().any(|space| reached.contains(space)),
            "the CI job {name} is outside this space's scope"
        );
        Ok(())
    }

    /// Refuse the queue entry `id` that `caller`'s `start` names unless it
    /// is the one launch of the existing workspace `start` reopens, whoever
    /// queued it, which the caller could cancel and queue again.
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

    /// Refuse the workspace the launch `entry`, which left the queue,
    /// started its agent in unless `caller`'s scope reaches it.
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

    /// Confine a workspace start of `caller` to its own tree: below its own
    /// space unless `parent` names one below it, from a copy of a workspace
    /// it reaches, or reopening a workspace below its own, which keeps its
    /// place.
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

    /// Confine what a workspace start of `caller` opens to its own tree: a
    /// copy of a workspace it reaches, or a workspace below its own that it
    /// reopens.
    pub async fn confine_workspace_source(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        start: &mut crate::protocol::operations::WorkspaceStart,
    ) -> Result<()> {
        use crate::protocol::operations::WorkspaceStart;
        match start {
            WorkspaceStart::Workspace(workspace) => {
                self.reopened_below(daemon, caller, workspace).await
            }
            WorkspaceStart::Copy { source, .. } => self.copy_within(daemon, caller, source).await,
            _ => Ok(()),
        }
    }

    /// Name by ID the existing workspace `workspace` that `caller`'s launch
    /// reopens for its agent, which must be one its scope reaches other
    /// than its own.
    pub async fn reopened_below(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        workspace: &mut SpaceSelector,
    ) -> Result<()> {
        let workspace = self
            .workspace_below(daemon, caller, workspace, WORKER_REFUSAL)
            .await?;
        let space = daemon.spaces().space(workspace).await?;
        self.ensure_reaches(daemon, caller, &space, Question::Control)
            .await?;
        *workspace = SpaceSelector::id(&space.id);
        Ok(())
    }

    /// The workspace below `caller`'s own space, which its scope reaches,
    /// whose worker it queues in `mode`, the default mode without one,
    /// refused with `given` permissions the caller does not hold.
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
        let target = self
            .workspace_below(daemon, caller, workspace, WORKER_REFUSAL)
            .await?;
        self.ensure_reaches(
            daemon,
            caller,
            &daemon.spaces().space(target).await?,
            Question::Control,
        )
        .await?;
        (self.ensure_agent_held(daemon, caller, target, &mode, given)).await?;
        Ok(target)
    }

    /// The caller's own repository, which `repository` must select, or
    /// for a chat without a repository, whose own is every registered one,
    /// the one it selects; `refusal` says why another is refused.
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

/// The task spaces of the CI jobs whose runs are for one of `seen`, the
/// spaces a caller sees, which reaches the jobs as it reaches their entries.
/// The task spaces themselves sit below the system space, which no scope
/// reaches.
async fn reached_job_spaces(daemon: &dyn Daemon, seen: &[Space]) -> Result<Vec<SpaceId>> {
    let entries = daemon.queue().queue_entries().await?.into_iter();
    Ok(entries
        .filter(|entry| {
            (entry.job.iter().flat_map(|job| &job.space_ids))
                .any(|run_space| seen.iter().any(|space| &space.id == run_space))
        })
        .filter_map(|entry| entry.space().cloned())
        .collect())
}

/// Whether a caller of the space `own` may act on `entry` as far as its own
/// space goes: an entry of another space, or a command its own `shoal run`
/// queued. Its own agent's launches and restores are for the spaces above
/// it, as a stopped agent restores only from there.
fn own_space_allows(entry: &QueueEntry, own: &SpaceId) -> bool {
    entry.kind == QueueKind::Command || entry.space() != Some(own)
}

/// The spaces through which a scope reaches `entry`: its own, the spaces a
/// CI job's run is for, or a new space's launch's parent among `parents`.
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

/// Order `spaces` with the space `own` first, then the spaces below it, then
/// the rest, each part in its order before.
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

/// Whether the space `id` lies below `own` through `parents`, each space's
/// parent. A tree has no more levels than spaces, which bounds a cycle.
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
