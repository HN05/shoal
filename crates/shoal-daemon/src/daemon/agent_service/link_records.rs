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
use rusqlite::{Connection, OptionalExtension, params};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_links::wait::followed::{awaits_activity, watches_open_pr};
use shoal_store::WORKSPACE_COLUMNS;
use shoal_store::{Read, Write};

impl LinkRecords for AgentRecords {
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
        let mut statement = read.prepare(&format!(
            "SELECT {WORKSPACE_COLUMNS} FROM spaces JOIN workspaces USING(id)
             WHERE (?1 IS NULL OR repository_id=?1) AND id=?2"
        ))?;
        let mut workspaces = Vec::new();
        for linked in shoal_links::issue::details::of_issue(read.state(), url) {
            let found =
                statement.query_row(params![repository, linked.key], shoal_store::workspace);
            workspaces.extend(found.optional()?);
        }
        workspaces.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(workspaces)
    }
}

/// The space `id` and the spaces below it whose activity its agent receives
/// while the spaces `own` have agents of their own.
fn received(db: &Connection, id: &SpaceId, own: &OwnAgents) -> Result<Vec<SpaceId>> {
    let children = tree::delegated(db, id, own)?.into_iter();
    Ok(std::iter::once(id.to_owned())
        .chain(children.map(|child| child.id))
        .collect())
}
