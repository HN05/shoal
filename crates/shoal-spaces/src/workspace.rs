//! The workspace records the daemon reads.
use shoal_store::{Read, State};
pub mod added;
mod adoption;
mod availability;
pub mod base_space;
mod branch_change;
pub mod branches;
pub mod checkpoints;
pub mod commits;
pub mod conflicts;
pub mod copies;
pub mod creation;
mod diff;
mod disowned;
pub mod fast_forward;
pub mod kept_branches;
pub mod lifecycle;
pub mod location;
pub mod merge;
pub mod ownership;
mod parents;
pub(crate) mod record;
pub mod refresh;
pub mod repository_move;
pub mod reservation;
pub mod revert;
pub mod reviewers;
pub mod setup;
pub mod stack;
pub mod status;
pub mod unfinished;
pub mod usage;
pub mod xcode;

use crate::Spaces;
use crate::daemon::{Daemon, Records};
pub(crate) use branch_change::IntentKind;
pub use branch_change::changing_branch;
pub use branches::NewWorktreeOptions;
pub use copies::CopyPlace;
#[cfg(any(test, feature = "test-support"))]
pub use creation::pending_copy_source;
pub use creation::{
    Holder, NewWorkspace, SeededRevision, awaits_seeded_worktree, pending_revisions,
    seeded_revision,
};
pub use merge::squash_message;
pub use ownership::VerifiedWorktree;

use crate::{
    model::{Execution, Workspace},
    workspace_usage::WorkspaceSample,
    {spaces::status::SpaceRecords, store},
};
use anyhow::Result;
use shoal_daemon_base::containers::ContainerUsage;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::status::Inspection;

impl Spaces {
    pub async fn list_workspaces(&self) -> Result<Vec<Workspace>> {
        self.list_workspaces_within(None).await
    }

    /// Every workspace without `root`. By name. Only the selected workspaces
    /// load their details.
    pub async fn list_workspaces_within(&self, root: Option<&SpaceId>) -> Result<Vec<Workspace>> {
        let (root, records) = (root.cloned(), self.records.clone());
        self.store
            .read(move |db| workspaces_within(db, &*records, root.as_ref()))
            .await
    }

    /// From the latest sample.
    pub fn workspace_usage(&self, id: &SpaceId) -> Option<crate::model::WorkspaceUsage> {
        let now = tokio::time::Instant::now();
        self.usage.with_workspaces(|usages| usages.get(id, now))
    }

    /// What of the workspace's usage its containers held at the latest
    /// sample.
    pub fn workspace_containers(&self, id: &SpaceId) -> Option<ContainerUsage> {
        let now = tokio::time::Instant::now();
        self.usage
            .with_workspaces(|usages| usages.containers(id, now))
    }

    /// What the latest sample found of the workspace `id`, with the
    /// programs its processes ran.
    pub fn workspace_sample(&self, id: &SpaceId) -> Option<WorkspaceSample> {
        let now = tokio::time::Instant::now();
        let sampled = self
            .usage
            .with_workspaces(|usages| usages.sampled(id, now))?;
        Some(WorkspaceSample {
            usage: sampled.usage,
            programs: sampled.programs,
            sampled_at: sampled.taken_at,
        })
    }

    /// In any state.
    pub async fn workspace_has_executions(&self, id: &SpaceId) -> Result<bool> {
        let id = id.to_owned();
        Ok(crate::executions::execution_count(&self.store.state(), &id, None) > 0)
    }

    /// In every state.
    pub async fn workspace_executions(&self, id: &SpaceId) -> Result<Vec<Execution>> {
        let id = id.to_owned();
        store::executions(&self.store.state(), &id)
    }

    /// Counts without decoding the records.
    pub async fn workspace_execution_count(&self, id: &SpaceId) -> Result<usize> {
        let id = id.to_owned();
        Ok(crate::executions::execution_count(
            &self.store.state(),
            &id,
            None,
        ))
    }

    pub async fn inspect_workspace(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Inspection> {
        self.inspect_workspace_at(daemon, selector, None).await
    }

    /// [`Self::inspect_workspace`], of `worktree` as the space reaches it
    /// through its write access, when given.
    pub async fn inspect_workspace_at(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        worktree: Option<&shoal_ids::worktree_ids::WorktreeId>,
    ) -> Result<Inspection> {
        let workspace = self.workspace_at(selector, worktree).await?;
        let simulators = daemon.leases().list_simulators(Some(&workspace.id)).await?;
        let SpaceRecords {
            issues,
            pr_cleanup,
            completion,
        } = self.space_records(daemon, &workspace.id).await?;
        let places = (daemon
            .places()
            .owned_places(Some(workspace.id.clone()))
            .await?
            .into_iter())
        .map(|(_, place)| place)
        .collect();
        let selector = SpaceSelector::id(&workspace.id);
        let resources = daemon.leases().list_resources(Some(&selector)).await?;
        let state = self.store.state();
        let mut inspection = Inspection {
            issues,
            completion,
            pr_cleanup,
            executions: store::executions(&state, &workspace.id)?,
            places,
            ports: self.records.leases().workspace_ports(&state, &workspace.id),
            resources,
            simulators,
            workspace,
            machine: None,
        };
        daemon
            .executions()
            .annotate_stops(&mut inspection.executions)
            .await;
        Ok(inspection)
    }

    /// Automatic cleanup restarts its idle timer, and the store keeps the
    /// time for idle periods that must survive a restart.
    pub async fn touch(&self, id: &SpaceId) {
        self.usage.record_activity(id);
        let id = id.to_owned();
        let recorded = self
            .store
            .write(move |db| {
                let now = crate::time::UnixTime::now();
                record::update(db, &id, |stored| stored.active_at = Some(now))?;
                Ok(())
            })
            .await;
        if let Err(error) = recorded {
            crate::log!("activity time not recorded: {error:#}");
        }
    }

    /// A workspace without any starts its idle period now. A chat records no
    /// such time.
    pub async fn active_at(&self, id: &SpaceId) -> Result<Option<crate::time::UnixTime>> {
        let id = id.to_owned();
        self.store
            .write(move |db| {
                let now = crate::time::UnixTime::now();
                let stored = record::update(db, &id, |stored| {
                    stored.active_at.get_or_insert(now);
                })?;
                Ok(stored.and_then(|stored| stored.active_at))
            })
            .await
    }

    /// Record that the workspace `id` was last active `at`.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn set_active_at(&self, id: &SpaceId, at: crate::time::UnixTime) -> Result<()> {
        let id = id.to_owned();
        self.store
            .write(move |db| {
                record::update(db, &id, |stored| stored.active_at = Some(at))?;
                Ok(())
            })
            .await
    }

    /// The worktrees no space works in, as [`held_worktrees`] lists them.
    pub async fn held_worktrees(&self) -> Result<Vec<Workspace>> {
        let records = self.records.clone();
        (self.store)
            .read(move |db| held_worktrees(db, &*records))
            .await
    }

    /// Drops the in-memory bookkeeping of a workspace that no longer exists.
    pub async fn forget_workspace(&self, daemon: &dyn Daemon, id: &SpaceId) {
        self.usage.forget_workspace(id);
        daemon.config_rejections().forget_rejected_config(id);
        daemon.stops().forget_workspace_executions(id).await;
    }
}

/// Every workspace without `root`, by name, each with its details.
pub fn workspaces_within(
    db: &Read<'_>,
    records: &dyn Records,
    root: Option<&SpaceId>,
) -> Result<Vec<Workspace>> {
    let below = root.map(|root| super::tree::subtree(db.state(), root));
    let mut workspaces = shoal_store::spaces::workspaces_among(db.state(), below.as_deref())?;
    workspaces.sort_by(|a, b| a.name.cmp(&b.name));
    let repositories = store::repositories(db.state());
    for workspace in &mut workspaces {
        load_details(db, records, &repositories, workspace)?;
    }
    super::spaces::load_states(db, records, &mut workspaces)?;
    Ok(workspaces)
}

/// Every worktree, by name, each with its details: as the space working
/// in it acts in it, else as [`held_worktrees`] lists it.
pub fn every_worktree(db: &Read<'_>, records: &dyn Records) -> Result<Vec<Workspace>> {
    let mut worktrees = workspaces_within(db, records, None)?;
    worktrees.extend(held_worktrees(db, records)?);
    worktrees.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(worktrees)
}

/// The worktrees no space works in, each with its details, as the first
/// space with access to it, its holder, acts in it. A worktree no space
/// reaches is left out.
pub fn held_worktrees(db: &Read<'_>, records: &dyn Records) -> Result<Vec<Workspace>> {
    let state = db.state();
    let mut held = Vec::new();
    for row in shoal_store::spaces::workspace_rows(state) {
        if shoal_store::spaces::worker(state, row).is_some() {
            continue;
        }
        let Some(holder) = crate::accesses::records::acting_in(state, &row.id, None) else {
            continue;
        };
        held.extend(recorded_workspace_in(db, records, &holder, &row.id)?);
    }
    Ok(held)
}

pub(crate) fn recorded_workspace(
    db: &Read<'_>,
    records: &dyn Records,
    id: &SpaceId,
) -> Result<Option<Workspace>> {
    let Some(mut workspace) = shoal_store::spaces::find_workspace(db.state(), id)? else {
        return Ok(None);
    };
    load_details(
        db,
        records,
        &store::repositories(db.state()),
        &mut workspace,
    )?;
    super::spaces::load_states(db, records, std::slice::from_mut(&mut workspace))?;
    Ok(Some(workspace))
}

/// The worktree `worktree` as the space `id` acts in it, with its details,
/// whether or not the space's agent works there.
pub(crate) fn recorded_workspace_in(
    db: &Read<'_>,
    records: &dyn Records,
    id: &SpaceId,
    worktree: &shoal_ids::worktree_ids::WorktreeId,
) -> Result<Option<Workspace>> {
    let Some(mut workspace) = shoal_store::spaces::find_workspace_in(db.state(), id, worktree)?
    else {
        return Ok(None);
    };
    load_details(
        db,
        records,
        &store::repositories(db.state()),
        &mut workspace,
    )?;
    super::spaces::load_states(db, records, std::slice::from_mut(&mut workspace))?;
    // A disposable space's policy covers only the worktree it works in: a
    // worktree it holds keeps its work as any worktree does.
    if shoal_store::spaces::worktree_of(db.state(), id).as_ref() != Some(worktree) {
        workspace.disposable = false;
    }
    Ok(Some(workspace))
}

/// `repositories` holds the workspace's own.
fn load_details(
    db: &Read<'_>,
    records: &dyn Records,
    repositories: &[crate::model::Repository],
    workspace: &mut Workspace,
) -> Result<()> {
    super::spaces::load_shared(db, workspace)?;
    workspace.tmp_dir = tmp_dir(repositories, workspace);
    stack::load(db.state(), workspace);
    copies::load(db, workspace)?;
    workspace.completion = crate::spaces::done::rows::read(db.state(), &workspace.id);
    workspace.preparation_waits = preparation_waits(db.state(), &workspace.id);
    super::spaces::load_recorded(db.state(), records, workspace)?;
    workspace.latest_review = records.reviews().latest_review(db, &workspace.id)?;
    Ok(())
}

/// What the workspace's preparation waits for, while it waits.
pub fn preparation_waits(state: &State, id: &SpaceId) -> Option<crate::model::PreparationWait> {
    crate::starts::waiting::records::waits(state, id)
}

/// The temporary directory of `workspace`, in the directory of its
/// repository among `repositories`.
fn tmp_dir(
    repositories: &[crate::model::Repository],
    workspace: &Workspace,
) -> Option<std::path::PathBuf> {
    (repositories.iter())
        .find(|repository| Some(&repository.id) == Some(workspace.repository_id()))
        .map(|repository| shoal_core::tmp_dirs::locate(repository, &workspace.id))
}

#[cfg(test)]
mod tests;
