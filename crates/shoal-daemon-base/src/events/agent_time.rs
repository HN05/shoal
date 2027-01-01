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
use shoal_store::{Read, State};

pub type AgentTime = HashMap<(RepositoryId, Option<ModeName>), Duration>;

const AGENT_EVENTS: [EventKind; 3] = [
    EventKind::AgentStarted,
    EventKind::AgentStopped,
    EventKind::AgentExited,
];

struct Row {
    space: SpaceId,
    repository: RepositoryId,
    started: bool,
    at: UnixTime,
    execution: Option<ExecutionId>,
    mode: Option<ModeName>,
}

pub fn running_since(db: &Read<'_>, since: UnixTime, now: UnixTime) -> Result<AgentTime> {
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
        if runs(db.state(), start.execution.as_ref()) {
            add(start, now);
        }
    }
    Ok(time)
}

fn running_at<'a>(
    db: &Read<'_>,
    since: UnixTime,
    read: impl Iterator<Item = &'a SpaceId>,
) -> Result<HashMap<SpaceId, Row>> {
    let mut spaces: HashSet<SpaceId> = shoal_store::spaces::ids(db.state()).into_iter().collect();
    spaces.extend(read.cloned());
    let mut running = HashMap::new();
    for space in spaces {
        if let Some(start) = started_before(db, &space, since)? {
            running.insert(space, start);
        }
    }
    Ok(running)
}

fn runs(state: &State, id: Option<&ExecutionId>) -> bool {
    id.is_some_and(|id| shoal_store::executions::get(state, id).is_some())
}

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

fn started_before(db: &Connection, space: &SpaceId, since: UnixTime) -> Result<Option<Row>> {
    let query = Query {
        until: Some(since),
        ..journal_query(Some(space), Some(&AGENT_EVENTS), Query::newest(1))
    };
    let newest = read_events(db, &query)?.pop();
    Ok(newest.and_then(row).filter(|row| row.started))
}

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
