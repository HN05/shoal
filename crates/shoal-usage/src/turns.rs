use std::collections::{HashMap, HashSet};

use shoal_ids::{agent_session_ids::AgentSessionId, execution_ids::ExecutionId};
use shoal_protocol::{
    change_log::Sequence,
    usage::{Tokens, Turn},
};
use shoal_time::UnixTime;

use crate::record::{Agent, Usage};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Recorded {
    pub sequence: Sequence,
    pub at: UnixTime,
    pub usage: Usage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstTurn {
    pub sequence: Sequence,
    pub at: UnixTime,
    pub turn: Turn,
}

pub(crate) fn latest(records: &[Recorded]) -> Option<Turn> {
    debug_assert_oldest_first(records);
    let newest = records.iter().rev().find_map(main_turn)?;
    summed(records, &newest)
}

pub(crate) fn first_turns(
    records: &[Recorded],
    executions: &HashSet<ExecutionId>,
) -> HashMap<ExecutionId, FirstTurn> {
    debug_assert_oldest_first(records);
    let mut firsts: HashMap<ExecutionId, (TurnKey, &Recorded)> = HashMap::new();
    for record in records {
        let Some(key) = main_turn(record) else {
            continue;
        };
        if executions.contains(&key.execution) && !firsts.contains_key(&key.execution) {
            firsts.insert(key.execution.clone(), (key, record));
        }
    }
    (firsts.into_iter())
        .filter_map(|(execution, (key, first))| {
            let first = FirstTurn {
                sequence: first.sequence,
                at: first.at,
                turn: summed(records, &key)?,
            };
            Some((execution, first))
        })
        .collect()
}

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

fn debug_assert_oldest_first(records: &[Recorded]) {
    debug_assert!(
        records.is_sorted_by_key(|record| record.sequence),
        "usage records read oldest first"
    );
}

#[cfg(test)]
mod tests;
