//! The first turn after each agent start that a log shows, derived from
//! the usage of the turn's responses.
use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use shoal_daemon_base::events::Shown;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::{
    events::{EventCursor, SpaceEvent},
    log::{LogEntry, TurnEntry},
    space_names::SpaceName,
};
use shoal_store::log::Sequence;
use shoal_usage::FirstTurn;

use crate::daemon::Manager;

impl Manager {
    /// The newest `limit` of the entries `shown` holds, oldest first, and
    /// of the first turns of the agents whose starts they show, as the
    /// usage recorded through the same entry of the change log. A turn
    /// recorded later would come before an event recorded meanwhile, which
    /// a followed log, past the turn, would then never print.
    pub(super) async fn with_first_turns(&self, shown: Shown, limit: u32) -> Result<Vec<LogEntry>> {
        let Shown { entries, through } = shown;
        let mut turns = Vec::new();
        for (space, Started { starts, names }) in starts(&entries) {
            let firsts = (self.usage).first_turns(&space, starts, through).await?;
            turns.extend((firsts.into_iter()).filter_map(|(execution, first)| {
                let name = names.get(&execution)?;
                Some(entry(&space, name, first))
            }));
        }
        Ok(newest(entries, turns, limit))
    }
}

/// The agents a space's log shows the starts of, by their execution: the
/// entry of each start, and the space's name it recorded.
#[derive(Default)]
struct Started {
    starts: Vec<(ExecutionId, Sequence)>,
    names: HashMap<ExecutionId, SpaceName>,
}

/// The agents whose starts `entries` show, by their space.
fn starts(entries: &[LogEntry]) -> BTreeMap<SpaceId, Started> {
    let mut starts: BTreeMap<SpaceId, Started> = BTreeMap::new();
    for entry in entries {
        let LogEntry::Event(event) = entry else {
            continue;
        };
        let details = &event.details;
        let SpaceEvent::AgentStarted { agent } = &details.event else {
            continue;
        };
        let Some(execution) = agent.execution_id.clone() else {
            continue;
        };
        let started = starts.entry(details.space_id.clone()).or_default();
        (started.names).insert(execution.clone(), details.name.clone());
        (started.starts).push((execution, Sequence::new(event.id.id())));
    }
    starts
}

/// The log entry of `first`, the first turn of an agent of the space
/// `space`, which `name` names.
fn entry(space: &SpaceId, name: &SpaceName, first: FirstTurn) -> LogEntry {
    LogEntry::Turn(Box::new(TurnEntry {
        id: EventCursor::new(first.sequence.get()),
        created_at: first.at,
        space_id: space.clone(),
        name: name.clone(),
        turn: first.turn,
    }))
}

/// The newest `limit` of `entries` and `turns`, oldest first.
fn newest(entries: Vec<LogEntry>, turns: Vec<LogEntry>, limit: u32) -> Vec<LogEntry> {
    let mut all: Vec<LogEntry> = entries.into_iter().chain(turns).collect();
    all.sort_by_key(LogEntry::id);
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    let dropped = all.len().saturating_sub(limit);
    all.split_off(dropped)
}

#[cfg(test)]
mod tests;
