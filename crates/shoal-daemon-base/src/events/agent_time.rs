//! How long the agents of each repository ran, by the journal's starts and
//! ends of each space's agent.
use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    time::Duration,
};

use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::{execution_ids::ExecutionId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::config::modes::ModeName;

use super::{EventItem, EventKind, journal_query, read_events};
use crate::time::UnixTime;
use shoal_store::log::{Query, Sequence};

/// How long the agents of a repository's spaces ran in one mode, none
/// for those whose events record none.
pub type AgentTime = HashMap<(RepositoryId, Option<ModeName>), Duration>;

/// The kinds of agent events, by which a read selects them through the
/// index of the log's kinds and times.
const AGENT_EVENTS: [EventKind; 3] = [
    EventKind::AgentStarted,
    EventKind::AgentStopped,
    EventKind::AgentExited,
];

/// An agent event of a space in a repository.
struct Row {
    space: SpaceId,
    repository: RepositoryId,
    started: bool,
    at: UnixTime,
    execution: Option<ExecutionId>,
    mode: Option<ModeName>,
}

/// How long the agents of each repository's spaces ran from `since` until
/// `now`, by mode. A start runs until the end of its execution's agent,
/// and counts from `since` when it came before. An end counts only after
/// its execution's start, so a launch that failed before its agent
/// started counts nothing. A start without an end runs until `now` only
/// while the store keeps its execution, so one whose end went unrecorded
/// counts nothing.
pub fn running_since(db: &Connection, since: UnixTime, now: UnixTime) -> Result<AgentTime> {
    let rows = rows(db, since)?;
    let mut running = running_at(db, since, rows.iter().map(|row| &row.space))?;
    let mut time = AgentTime::new();
    let mut add = |start: Row, to: UnixTime| {
        let from = start.at.max(since);
        *time.entry((start.repository, start.mode)).or_default() += to.duration_since(from);
    };
    for row in rows {
        if row.started {
            running.insert(row.space.clone(), row);
        } else if let Entry::Occupied(start) = running.entry(row.space.clone())
            && start.get().execution == row.execution
        {
            add(start.remove(), row.at);
        }
    }
    for start in running.into_values() {
        if runs(db, start.execution.as_ref())? {
            add(start, now);
        }
    }
    Ok(time)
}

/// The agents that ran as `since` began, by space, among the spaces that
/// exist now, where an agent may still run, and the spaces of `read`.
fn running_at<'a>(
    db: &Connection,
    since: UnixTime,
    read: impl Iterator<Item = &'a SpaceId>,
) -> Result<HashMap<SpaceId, Row>> {
    let mut spaces: HashSet<SpaceId> = (db.prepare("SELECT id FROM spaces")?)
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    spaces.extend(read.cloned());
    let mut running = HashMap::new();
    for space in spaces {
        if let Some(start) = started_before(db, &space, since)? {
            running.insert(space, start);
        }
    }
    Ok(running)
}

/// Whether the store still keeps the execution `id`, which it forgets once
/// its agent ended.
fn runs(db: &Connection, id: Option<&ExecutionId>) -> Result<bool> {
    let Some(id) = id else {
        return Ok(false);
    };
    Ok(shoal_store::find_execution(db, id)?.is_some())
}

/// The agent events of spaces in a repository since `since`, oldest first.
fn rows(db: &Connection, since: UnixTime) -> Result<Vec<Row>> {
    let query = Query {
        since: Some(since),
        ..journal_query(
            None,
            Some(&AGENT_EVENTS),
            Query::after(Sequence::START, u32::MAX),
        )
    };
    Ok(read_events(db, &query)?
        .into_iter()
        .filter_map(row)
        .collect())
}

/// The start of the agent the space `space` ran as `since` began, none
/// when its newest agent event before then is no start.
fn started_before(db: &Connection, space: &SpaceId, since: UnixTime) -> Result<Option<Row>> {
    let query = Query {
        until: Some(since),
        ..journal_query(Some(space), Some(&AGENT_EVENTS), Query::newest(1))
    };
    let newest = read_events(db, &query)?.pop();
    Ok(newest.and_then(row).filter(|row| row.started))
}

/// The agent event `item` holds, none for another event or one of a space
/// in no repository.
fn row(item: EventItem) -> Option<Row> {
    let EventItem::Event(event) = item else {
        return None;
    };
    let details = event.details;
    let agent = details.event.agent()?;
    Some(Row {
        space: details.space_id.clone(),
        repository: details.repository_id.clone()?,
        started: details.kind() == EventKind::AgentStarted,
        at: event.created_at,
        execution: agent.execution_id.clone(),
        mode: agent.mode.clone(),
    })
}

#[cfg(test)]
mod tests;
