//! The records of other subsystems the repositories read and write in
//! their own transactions.
use shoal_store::Write;
use std::{collections::BTreeMap, path::Path, sync::Arc};

use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_repositories::daemon::{
    AlertRecords, ApprovalRecords, JobRecords, LeaseRecords, QueueRecords, Records, SpaceRecords,
};

use crate::{
    daemon::{
        agent_queue,
        lease_service::DaemonRecords,
        resources::{self, Scope},
        store,
    },
    model::Workspace,
    state::WorkspaceState,
};

/// The records of the daemon's other subsystems, as the repositories read
/// and write them in their own transactions, with the spaces' records of
/// theirs.
pub(crate) struct RepositoryRecords(pub(crate) Arc<dyn shoal_spaces::daemon::Records>);

impl Records for RepositoryRecords {
    fn spaces(&self) -> &dyn SpaceRecords {
        self
    }

    fn leases(&self) -> &dyn LeaseRecords {
        self
    }

    fn queue(&self) -> &dyn QueueRecords {
        self
    }

    fn approvals(&self) -> &dyn ApprovalRecords {
        self
    }

    fn jobs(&self) -> &dyn JobRecords {
        self
    }

    fn alerts(&self) -> &dyn AlertRecords {
        self
    }
}

impl SpaceRecords for RepositoryRecords {
    fn workspaces(&self, db: &Connection) -> Result<Vec<Workspace>> {
        super::super::workspace::workspaces_within(db, &*self.0, None)
    }

    fn removal_depth(&self, db: &Connection, id: &SpaceId) -> Result<u32> {
        super::super::tree::removal_depth(db, id)
    }

    fn reconcile_workspaces(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
        tx.execute(
            "UPDATE workspaces SET state=?2 WHERE id IN (SELECT id FROM spaces WHERE repository_id=?1)",
            params![id, WorkspaceState::Reconciling],
        )?;
        Ok(())
    }

    fn restore_workspace_state(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        state: WorkspaceState,
    ) -> Result<()> {
        // A daemon restart quarantined it with an error that no longer
        // applies once the move finished.
        tx.execute(
            "UPDATE workspaces SET state=?2,
                error=CASE WHEN ?2=?3 THEN NULL ELSE error END
                WHERE id=?1",
            params![id, state, WorkspaceState::Ready],
        )?;
        Ok(())
    }

    fn spaces_kept(&self, db: &Connection, id: &RepositoryId) -> Result<bool> {
        store::exists(
            db,
            "SELECT 1 FROM spaces WHERE repository_id=?1
            UNION ALL SELECT 1 FROM kept_branches WHERE repository_id=?1
            UNION ALL SELECT 1 FROM checkpoints
                WHERE repository_id=?1 AND expires_at > unixepoch()
            UNION ALL SELECT 1 FROM removed_spaces
                WHERE repository_id=?1 AND expires_at > unixepoch()
            UNION ALL SELECT 1 FROM removed_space_files JOIN space_files USING(space_id)
                WHERE repository_id=?1 AND expires_at > unixepoch()",
            [id],
        )
    }

    fn chats_in(&self, db: &Connection, id: &RepositoryId) -> Result<bool> {
        let chats =
            "SELECT 1 FROM spaces WHERE repository_id=?1 AND id NOT IN (SELECT id FROM workspaces)";
        store::exists(db, chats, [id])
    }

    fn workspace_states(
        &self,
        db: &Connection,
        id: &RepositoryId,
    ) -> Result<BTreeMap<SpaceId, WorkspaceState>> {
        Ok(db
            .prepare(
                "SELECT id,state FROM spaces JOIN workspaces USING(id) WHERE repository_id=?1",
            )?
            .query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    fn rebase_workspace_paths(
        &self,
        tx: &Write<'_>,
        id: &RepositoryId,
        source: &Path,
        destination: &Path,
    ) -> Result<()> {
        let (from, to) = (source.to_string_lossy(), destination.to_string_lossy());
        tx.execute(
            &format!(
                "UPDATE workspaces SET path={}, git_dir={}
                    WHERE id IN (SELECT id FROM spaces WHERE repository_id=?1)",
                shoal_repositories::moves::paths::path_rebased("path"),
                shoal_repositories::moves::paths::path_rebased("git_dir")
            ),
            params![id, from, to],
        )?;
        crate::daemon::workspace_files::rebase(tx, id, source, destination)
    }
}

impl LeaseRecords for RepositoryRecords {
    fn ensure_no_external_leases(&self, db: &Connection, id: &RepositoryId) -> Result<()> {
        resources::ensure_no_external_leases(db, &DaemonRecords, id)
    }

    fn forget_repository_pools(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
        tx.execute(
            "DELETE FROM resource_pools WHERE scope=?1",
            [Scope::Repo(id.clone())],
        )?;
        Ok(())
    }

    fn borrowed(&self, db: &Connection, id: &RepositoryId) -> Result<bool> {
        resources::borrowed(db, &DaemonRecords, id)
    }

    fn checkout_leased(&self, db: &Connection, id: &RepositoryId) -> Result<bool> {
        let leased = "SELECT 1 FROM repository_resource_leases WHERE repository_id=?1";
        store::exists(db, leased, [id])
    }
}

impl QueueRecords for RepositoryRecords {
    fn queues_in(&self, db: &Connection, id: &RepositoryId) -> Result<bool> {
        agent_queue::store::queues_in(db, id)
    }

    fn queues_work_in(&self, db: &Connection, id: &RepositoryId) -> Result<bool> {
        agent_queue::store::queues_work_in(db, id)
    }
}

impl ApprovalRecords for RepositoryRecords {
    fn requests_in(&self, db: &Connection, id: &RepositoryId) -> Result<bool> {
        let active = "SELECT 1 FROM access_requests WHERE repository_id=?1 AND active=1";
        store::exists(db, active, [id])
    }

    fn rebase_proposal_files(
        &self,
        tx: &Write<'_>,
        source: &Path,
        destination: &Path,
    ) -> Result<()> {
        crate::daemon::approvals::proposals::rebase_files(tx, source, destination)
    }
}

impl JobRecords for RepositoryRecords {
    fn reruns_in(&self, db: &Connection, id: &RepositoryId) -> Result<bool> {
        store::exists(
            db,
            "SELECT 1 FROM ci_job_reruns WHERE repository_id=?1",
            [id],
        )
    }
}

impl AlertRecords for RepositoryRecords {
    fn rebase_attachments(&self, tx: &Write<'_>, source: &Path, destination: &Path) -> Result<()> {
        crate::daemon::alerts::rebase_attachments(tx, source, destination)
    }
}
