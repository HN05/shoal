//! The links' records: the spaces a test makes watch an open PR, which
//! await its activity.
use anyhow::Result;
use shoal_daemon_base::Absent;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::model::Workspace;
use shoal_store::{Read, Write, tree::OwnAgents};

use super::Recorded;
use crate::daemon::LinkRecords;

impl LinkRecords for Recorded {
    fn receives_merge_update(&self, _: &Read, _: &SpaceId, _: &OwnAgents) -> Result<bool> {
        Ok(false)
    }

    fn receives_open_pr_activity(&self, _: &Read, id: &SpaceId, _: &OwnAgents) -> Result<bool> {
        Ok(self.open_prs.lock().unwrap().contains(id))
    }

    fn awaits_item_activity(&self, read: &Read, id: &SpaceId, own: &OwnAgents) -> Result<bool> {
        self.receives_open_pr_activity(read, id, own)
    }

    fn agent_ended(&self, _: &Write<'_>, _: &SpaceId) -> Result<()> {
        Ok(())
    }

    fn issue_workspaces(
        &self,
        read: &Read,
        repository: Option<&RepositoryId>,
        url: &str,
    ) -> Result<Vec<Workspace>> {
        Absent.issue_workspaces(read, repository, url)
    }
}
