//! The workspace records the daemon reads.
mod adoption;
mod availability;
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
pub mod setup;
pub mod stack;
pub mod status;
pub mod unfinished;
pub mod usage;
pub mod xcode;

use crate::Spaces;
use crate::daemon::{Daemon, Records};
use crate::starts::waiting::records::WaitRecord;
pub use branches::NewWorktreeOptions;
pub use copies::CopyPlace;
pub use creation::{NewWorkspace, build_pending_in, pending_revisions};
pub use merge::squash_message;
pub use ownership::VerifiedWorktree;
use shoal_store::records::Json;

use crate::{
    model::{Execution, Workspace},
    {spaces::status::SpaceRecords, store},
};
use anyhow::Result;
use rusqlite::OptionalExtension;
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

    /// In any state.
    pub async fn workspace_has_executions(&self, id: &SpaceId) -> Result<bool> {
        let id = id.to_owned();
        self.store
            .read(move |db| Ok(crate::executions::execution_count(db, &id, None)? > 0))
            .await
    }

    /// In every state.
    pub async fn workspace_executions(&self, id: &SpaceId) -> Result<Vec<Execution>> {
        let id = id.to_owned();
        self.store.read(move |db| store::executions(db, &id)).await
    }

    /// Counts without decoding the records.
    pub async fn workspace_execution_count(&self, id: &SpaceId) -> Result<usize> {
        let id = id.to_owned();
        self.store
            .read(move |db| crate::executions::execution_count(db, &id, None))
            .await
    }

    pub async fn inspect_workspace(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Inspection> {
        let workspace = self.workspace(selector).await?;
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
        let mut inspection = self
            .store
            .read(move |db| {
                Ok(Inspection {
                    issues,
                    completion,
                    pr_cleanup,
                    executions: store::executions(db, &workspace.id)?,
                    places,
                    ports: store::ports(db, Some(&workspace.id))?,
                    resources,
                    simulators,
                    workspace,
                    machine: None,
                })
            })
            .await?;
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

    /// Drops the in-memory bookkeeping of a workspace that no longer exists.
    pub async fn forget_workspace(&self, daemon: &dyn Daemon, id: &SpaceId) {
        self.usage.forget_workspace(id);
        daemon.config_rejections().forget_rejected_config(id);
        daemon.stops().forget_workspace_executions(id).await;
    }
}

/// Every workspace without `root`, by name, each with its details.
pub fn workspaces_within(
    db: &rusqlite::Connection,
    records: &dyn Records,
    root: Option<&SpaceId>,
) -> Result<Vec<Workspace>> {
    let mut workspaces = db
        .prepare_cached(&super::tree::subtree_query(store::WORKSPACE_COLUMNS))?
        .query_map([root], store::workspace)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    workspaces.sort_by(|a, b| a.name.cmp(&b.name));
    let repositories = records.repositories().all(db)?;
    for workspace in &mut workspaces {
        load_details(db, records, &repositories, workspace)?;
    }
    Ok(workspaces)
}

pub(crate) fn recorded_workspace(
    db: &rusqlite::Connection,
    records: &dyn Records,
    id: &SpaceId,
) -> Result<Option<Workspace>> {
    let query = format!(
        "SELECT {} FROM spaces JOIN workspaces USING(id) WHERE id=?1",
        store::WORKSPACE_COLUMNS
    );
    let workspace = db
        .prepare_cached(&query)?
        .query_row([id], store::workspace)
        .optional()?;
    let Some(mut workspace) = workspace else {
        return Ok(None);
    };
    load_details(
        db,
        records,
        &records.repositories().all(db)?,
        &mut workspace,
    )?;
    Ok(Some(workspace))
}

/// `repositories` holds the workspace's own.
fn load_details(
    db: &rusqlite::Connection,
    records: &dyn Records,
    repositories: &[crate::model::Repository],
    workspace: &mut Workspace,
) -> Result<()> {
    super::spaces::load_shared(db, workspace)?;
    workspace.tmp_dir = tmp_dir(repositories, workspace);
    stack::load(db, workspace)?;
    copies::load(db, workspace)?;
    let running = Some(crate::state::ExecutionState::Running);
    workspace.running = crate::executions::execution_count(db, &workspace.id, running)? > 0;
    let completion = crate::spaces::done::rows::read(db, &workspace.id);
    workspace.completion = crate::spaces::done::rows::shown(&workspace.id, completion);
    workspace.preparation_waits = preparation_waits(db, &workspace.id)?;
    super::spaces::load_recorded(db, records, workspace)?;
    super::spaces::load_state(db, records, workspace)?;
    workspace.latest_review = records.reviews().latest_review(db, &workspace.id)?;
    Ok(())
}

/// What the workspace's preparation waits for, while it waits.
pub fn preparation_waits(
    db: &rusqlite::Connection,
    id: &SpaceId,
) -> Result<Option<crate::model::PreparationWait>> {
    let waits: Option<Json<WaitRecord>> = db
        .prepare_cached("SELECT waits FROM waiting_preparations WHERE workspace_id=?1")?
        .query_row([id], |row| row.get(0))
        .optional()?;
    Ok(waits.map(|waits| waits.into_inner().into()))
}

/// The temporary directory of `workspace`, in the directory of its
/// repository among `repositories`.
fn tmp_dir(
    repositories: &[crate::model::Repository],
    workspace: &Workspace,
) -> Option<std::path::PathBuf> {
    (repositories.iter())
        .find(|repository| Some(&repository.id) == workspace.repository_id.as_ref())
        .map(|repository| shoal_core::tmp_dirs::locate(repository, &workspace.id))
}

#[cfg(test)]
mod tests;
