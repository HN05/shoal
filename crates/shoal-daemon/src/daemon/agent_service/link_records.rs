//! The links' records.
use shoal_agents::daemon::LinkRecords;

use super::AgentRecords;
use crate::{
    daemon::{
        links,
        tree::{self, OwnAgents},
    },
    model::Workspace,
};
use anyhow::Result;
use shoal_agents::queued_starts::AwaitingRestores;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_links::wait::followed::{awaits_activity, watches_open_pr};
use shoal_store::{Read, Write};

impl LinkRecords for AgentRecords {
    fn admission_interests(&self) -> Vec<shoal_store::watches::Interest> {
        vec![shoal_links::wait::pending_dependents::<AwaitingRestores>()]
    }

    fn receives_merge_update(&self, read: &Read, id: &SpaceId, own: &OwnAgents) -> Result<bool> {
        Ok(received(read, id, own)?.iter().any(|space| {
            shoal_links::wait::merge_lookups::merge_update_pending(read.state(), space)
        }))
    }

    fn receives_open_pr_activity(
        &self,
        read: &Read,
        id: &SpaceId,
        own: &OwnAgents,
    ) -> Result<bool> {
        for space in received(read, id, own)? {
            if watches_open_pr(read.state(), &space)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn open_pr_interests(&self) -> Vec<shoal_store::watches::Interest> {
        shoal_links::wait::followed::open_pr_interests().into()
    }

    fn awaits_item_activity(&self, read: &Read, id: &SpaceId, own: &OwnAgents) -> Result<bool> {
        for space in received(read, id, own)? {
            if awaits_activity(read.state(), &space)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn agent_ended(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()> {
        links::issue::agent_ended(tx, id)
    }

    fn issue_workspaces(
        &self,
        read: &Read,
        repository: Option<&RepositoryId>,
        url: &str,
    ) -> Result<Vec<Workspace>> {
        let mut workspaces = Vec::new();
        for linked in shoal_links::issue::details::of_issue(read.state(), url) {
            let found = shoal_store::spaces::find_workspace(read.state(), &linked.key)?;
            workspaces.extend(found.filter(|workspace| {
                repository.is_none_or(|repository| workspace.repository.id == *repository)
            }));
        }
        workspaces.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(workspaces)
    }
}

/// The space `id` and the spaces below it whose activity its agent receives
/// while the spaces `own` have agents of their own.
fn received(db: &Read<'_>, id: &SpaceId, own: &OwnAgents) -> Result<Vec<SpaceId>> {
    let children = tree::delegated(db, id, own)?.into_iter();
    Ok(std::iter::once(id.to_owned())
        .chain(children.map(|child| child.id))
        .collect())
}
