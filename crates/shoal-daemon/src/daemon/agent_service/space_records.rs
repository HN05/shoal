//! The spaces' records.
use shoal_agents::daemon::{SpaceRecords, SpaceStatus, Steps, Waiting};

use super::AgentRecords;
use crate::{
    config::{modes::ModeName, permissions::PermissionsConfig},
    daemon::{approvals, progress, ready_marks, spaces, threads, tree},
    state::WorkspaceState,
};
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{space_names::SpaceSelector, state::ConversionTarget};
use shoal_store::Write;
use std::collections::{HashMap, HashSet};

impl SpaceRecords for AgentRecords {
    fn selected_space(&self, db: &Connection, selector: &SpaceSelector) -> Result<Option<SpaceId>> {
        spaces::selected(db, selector)
    }

    fn parent_ids(&self, db: &Connection) -> Result<HashMap<SpaceId, SpaceId>> {
        tree::parent_ids(db)
    }

    fn ensure_takes_alerts(&self, db: &Connection, id: &SpaceId) -> Result<()> {
        let present: Option<bool> = db
            .query_row(
                "SELECT state IS NOT ?2 FROM spaces LEFT JOIN workspaces USING(id) WHERE id=?1",
                params![id, WorkspaceState::Removing],
                |row| row.get(0),
            )
            .optional()?;
        ensure!(present.is_some(), "no space {id}");
        ensure!(present == Some(true), "the workspace is being removed");
        Ok(())
    }

    fn record_space_mode(
        &self,
        db: &Write<'_>,
        id: &SpaceId,
        mode: &ModeName,
        narrowing: &PermissionsConfig,
    ) -> Result<()> {
        db.execute(
            "UPDATE spaces SET mode=?2,narrowing=?3 WHERE id=?1",
            params![id, mode, shoal_store::narrowing_column(narrowing)],
        )?;
        Ok(())
    }

    fn converting_to_workspaces(&self, db: &Connection) -> Result<HashSet<SpaceId>> {
        Ok(db
            .prepare("SELECT space_id FROM space_conversions WHERE target=?1")?
            .query_map([ConversionTarget::Workspace], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    fn space_status(
        &self,
        db: &Connection,
        id: &SpaceId,
        pushing: &dyn Fn(&str) -> bool,
    ) -> Result<Option<SpaceStatus>> {
        let Some(name) = space_name(db, id)? else {
            return Ok(None);
        };
        Ok(Some(SpaceStatus {
            name,
            thread: threads::newest_waiting_for_user(db, id)?.map(|thread| Waiting {
                number: thread.number,
                about: first_line(
                    thread
                        .last_turn()
                        .map_or(&thread.name, |post| &post.post.text),
                ),
            }),
            approval: approvals::oldest_for_user(db, id, pushing)?.map(|request| Waiting {
                number: request.number,
                about: request.subject(),
            }),
            done: spaces::done::recorded(db, id)?.map(|completion| completion.summary),
            ready: (ready_marks::list(db, id)?.into_iter().next())
                .map(|mark| mark.url.map(|url| url.url().to_owned())),
            progress: progress::current(db, id)?.map_or_else(Steps::default, |progress| Steps {
                done: progress.done(),
                total: progress.steps.len(),
                line: progress.status,
            }),
        }))
    }
}

fn space_name(db: &Connection, id: &SpaceId) -> Result<Option<String>> {
    Ok(db
        .query_row("SELECT name FROM spaces WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .optional()?)
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().trim().to_owned()
}
