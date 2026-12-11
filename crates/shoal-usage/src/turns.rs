//! A turn's figures, derived from the usage records of its responses.
use std::collections::{HashMap, HashSet};

use shoal_ids::{agent_session_ids::AgentSessionId, execution_ids::ExecutionId};
use shoal_protocol::{
    change_log::Sequence,
    usage::{Tokens, Turn},
};
use shoal_time::UnixTime;

use crate::record::{Agent, Usage};

/// A usage record with the sequence and time of its entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Recorded {
    pub sequence: Sequence,
    pub at: UnixTime,
    pub usage: Usage,
}

/// The first turn an execution's agent ran, with the entry of its first
/// record, where a log shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstTurn {
    pub sequence: Sequence,
    pub at: UnixTime,
    pub turn: Turn,
}

/// The turn `records`, oldest first, hold last: that of the newest record
/// of a main agent's turn.
pub(crate) fn latest(records: &[Recorded]) -> Option<Turn> {
    let newest = records.iter().rev().find_map(main_turn)?;
    summed(records, &newest)
}

/// The first turn of each of `executions` that `records`, oldest first,
/// hold.
pub(crate) fn first_turns(
    records: &[Recorded],
    executions: &HashSet<ExecutionId>,
) -> HashMap<ExecutionId, FirstTurn> {
    let mut firsts = HashMap::new();
    for key in records.iter().filter_map(main_turn) {
        if executions.contains(&key.execution) && !firsts.contains_key(&key.execution) {
            firsts.insert(key.execution.clone(), key);
        }
    }
    (firsts.into_iter())
        .filter_map(|(execution, key)| {
            let first = records.iter().find(|record| key.holds(&record.usage))?;
            let turn = summed(records, &key)?;
            let first = FirstTurn {
                sequence: first.sequence,
                at: first.at,
                turn,
            };
            Some((execution, first))
        })
        .collect()
}

/// Whether `records`, oldest first, hold each of `executions`' first turn
/// whole: a later turn of its main agent follows it.
pub(crate) fn hold_first_turns(records: &[Recorded], executions: &HashSet<ExecutionId>) -> bool {
    executions.iter().all(|execution| {
        let mut turns = (records.iter())
            .filter_map(main_turn)
            .filter(|key| key.execution == *execution);
        let Some(first) = turns.next() else {
            return false;
        };
        turns.any(|key| key != first)
    })
}

/// A turn of an execution's session.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TurnKey {
    execution: ExecutionId,
    session: AgentSessionId,
    number: u32,
}

impl TurnKey {
    fn holds(&self, usage: &Usage) -> bool {
        usage.execution == self.execution
            && usage.session == self.session
            && usage.turn == Some(self.number)
    }
}

/// The turn the main agent's response `record` answered.
fn main_turn(record: &Recorded) -> Option<TurnKey> {
    let usage = &record.usage;
    if usage.agent != Agent::Main {
        return None;
    }
    Some(TurnKey {
        execution: usage.execution.clone(),
        session: usage.session.clone(),
        number: usage.turn?,
    })
}

/// The turn `key` names, summed from the records of `records` that answer
/// it.
fn summed(records: &[Recorded], key: &TurnKey) -> Option<Turn> {
    let answered: Vec<&Usage> = (records.iter())
        .map(|record| &record.usage)
        .filter(|usage| key.holds(usage))
        .collect();
    let main: Vec<&Usage> = (answered.iter().copied())
        .filter(|usage| usage.agent == Agent::Main)
        .collect();
    let (first, last) = (main.first()?, main.last()?);
    let tokens = (answered.iter()).fold(Tokens::default(), |sum, usage| sum.plus(usage.tokens));
    Some(Turn {
        execution: key.execution.clone(),
        session: key.session.clone(),
        number: key.number,
        model: first.model.clone(),
        responses: u32::try_from(answered.len()).unwrap_or(u32::MAX),
        tokens,
        cache_hit: first.tokens.cache_read > 0,
        context: last.tokens.input().saturating_add(last.tokens.output),
    })
}

#[cfg(test)]
mod tests;
