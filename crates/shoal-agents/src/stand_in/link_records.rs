//! The links' records: the spaces a test makes watch an open PR, which
//! await its activity.
use anyhow::Result;
use rusqlite::Connection;
use shoal_daemon_base::Absent;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::model::Workspace;
use shoal_store::{Write, tree::OwnAgents};

use super::Recorded;
use crate::daemon::LinkRecords;

impl LinkRecords for Recorded {
    fn receives_open_pr_activity(
        &self,
        _: &Connection,
        id: &SpaceId,
        _: &OwnAgents,
    ) -> Result<bool> {
        Ok(self.open_prs.lock().unwrap().contains(id))
    }

    fn awaits_item_activity(&self, db: &Connection, id: &SpaceId, own: &OwnAgents) -> Result<bool> {
        self.receives_open_pr_activity(db, id, own)
    }

    fn agent_ended(&self, _: &Write<'_>, _: &SpaceId) -> Result<()> {
        Ok(())
    }

    fn issue_workspaces(
        &self,
        db: &Connection,
        repository: Option<&RepositoryId>,
        url: &str,
    ) -> Result<Vec<Workspace>> {
        Absent.issue_workspaces(db, repository, url)
    }
}
