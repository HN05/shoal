//! The records of other subsystems the repositories read and write in
//! their own transactions.
use shoal_store::{Read, State, Write};
use std::{collections::BTreeMap, path::Path, sync::Arc};

use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_repositories::daemon::{
    AlertRecords, ApprovalRecords, JobRecords, LeaseRecords, QueueRecords, Records, SpaceRecords,
    TriggerRecords,
};

use crate::{
    daemon::{agent_queue, lease_service::DaemonRecords, resources, store, workspace},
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

    fn triggers(&self) -> &dyn TriggerRecords {
        self
    }

    fn alerts(&self) -> &dyn AlertRecords {
        self
    }
}

impl SpaceRecords for RepositoryRecords {
    fn workspaces(&self, db: &Read<'_>) -> Result<Vec<Workspace>> {
        workspace::workspaces_within(db, &*self.0, None)
    }

    fn removal_depth(&self, state: &State, id: &SpaceId) -> u32 {
        super::super::tree::removal_depth(state, id)
    }

    fn reconcile_workspaces(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
        workspace::repository_move::reconcile(tx, id)
    }

    fn restore_workspace_state(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        state: WorkspaceState,
    ) -> Result<()> {
        workspace::repository_move::restore(tx, id, state)
    }

    fn spaces_kept(&self, db: &Read<'_>, id: &RepositoryId) -> Result<bool> {
        let state = db.state();
        if workspace::kept_branches::kept_in(state, id)
            || workspace::checkpoints::unexpired_in(state, id)
        {
            return Ok(true);
        }
        if !store::spaces::facts_of_repository(db.state(), id).is_empty() {
            return Ok(true);
        }
        let now = shoal_protocol::time::UnixTime::now();
        let files_kept = (store::space_files::files(db.state()).into_iter())
            .filter(|file| file.repository_id.as_ref() == Some(id))
            .filter_map(|file| store::space_files::removed_files(db.state(), &file.space_id))
            .any(|removed| removed.expires_at > now);
        Ok(files_kept
            || store::exists(
                db,
                "SELECT 1 FROM removed_spaces WHERE repository_id=?1 AND expires_at > unixepoch()",
                [id],
            )?)
    }

    fn forget_removed_spaces(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
        shoal_spaces::restore::records::forget_repository(tx, id)
    }

    fn changing_branch(&self, state: &State, id: &SpaceId) -> bool {
        workspace::changing_branch(state, id)
    }

    fn chats_in(&self, db: &Read<'_>, id: &RepositoryId) -> Result<bool> {
        let spaces = store::spaces::facts_of_repository(db.state(), id);
        Ok(spaces.iter().any(|space| !space.worktree))
    }

    fn workspace_states(
        &self,
        db: &Read<'_>,
        id: &RepositoryId,
    ) -> Result<BTreeMap<SpaceId, WorkspaceState>> {
        Ok(
            (store::spaces::facts_of_repository(db.state(), id).into_iter())
                .filter_map(|space| Some((space.id, space.state?)))
                .collect(),
        )
    }

    fn rebase_workspace_paths(
        &self,
        tx: &Write<'_>,
        id: &RepositoryId,
        source: &Path,
        destination: &Path,
    ) -> Result<()> {
        workspace::repository_move::rebase_paths(tx, id, source, destination)
    }
}

impl LeaseRecords for RepositoryRecords {
    fn ensure_no_external_leases(&self, db: &Read<'_>, id: &RepositoryId) -> Result<()> {
        resources::ensure_no_external_leases(db, &DaemonRecords, id)
    }

    fn forget_repository_pools(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
        resources::forget_repository_pools(tx, id);
        Ok(())
    }

    fn borrowed(&self, db: &Read<'_>, id: &RepositoryId) -> Result<bool> {
        resources::borrowed(db, &DaemonRecords, id)
    }

    fn checkout_leased(&self, db: &Read<'_>, id: &RepositoryId) -> Result<bool> {
        Ok(resources::checkout_leased(db.state(), id))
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
    fn requests_in(&self, state: &State, id: &RepositoryId) -> Result<bool> {
        Ok(crate::daemon::approvals::active_in_repository(state, id))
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
    fn reruns_in(&self, state: &shoal_store::State, id: &RepositoryId) -> bool {
        shoal_runner::jobs::reruns_in(state, id)
    }
}

impl TriggerRecords for RepositoryRecords {
    fn forget_repository_triggers(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
        shoal_runner::triggers::forget_repository(tx, id)
    }
}

impl AlertRecords for RepositoryRecords {
    fn rebase_attachments(&self, tx: &Write<'_>, source: &Path, destination: &Path) -> Result<()> {
        crate::daemon::alerts::rebase_attachments(tx, source, destination);
        Ok(())
    }
}
