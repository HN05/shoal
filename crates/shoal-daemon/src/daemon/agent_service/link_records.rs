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
use rusqlite::{Connection, params};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_links::wait::followed::{watches_open_pr, watches_unfinished_run};
use shoal_store::WORKSPACE_COLUMNS;
use shoal_store::Write;

impl LinkRecords for AgentRecords {
    fn receives_open_pr_activity(
        &self,
        db: &Connection,
        id: &SpaceId,
        own: &OwnAgents,
    ) -> Result<bool> {
        for space in received(db, id, own)? {
            if watches_open_pr(db, &space)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn awaits_item_activity(&self, db: &Connection, id: &SpaceId, own: &OwnAgents) -> Result<bool> {
        for space in received(db, id, own)? {
            if watches_open_pr(db, &space)? || watches_unfinished_run(db, &space)? {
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
        db: &Connection,
        repository: Option<&RepositoryId>,
        url: &str,
    ) -> Result<Vec<Workspace>> {
        Ok(db
            .prepare(&format!(
                "SELECT {WORKSPACE_COLUMNS} FROM spaces JOIN workspaces USING(id)
                 WHERE (?1 IS NULL OR repository_id=?1)
                 AND id IN (SELECT space_id FROM space_issue WHERE url=?2) ORDER BY name"
            ))?
            .query_map(params![repository, url], shoal_store::workspace)?
            .collect::<rusqlite::Result<_>>()?)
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
