//! What the service knows of one user: the runs they asked for and the
//! evidence of what those made. The decisions here do no I/O.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use shoal_privileged_protocol::RunId;

use crate::operations::{Change, Records};

/// How many finished runs a ledger remembers, for callers that lost the
/// answer.
const REMEMBERED: usize = 256;
/// How many runs may wait for another attempt.
const MAX_INTERRUPTED: usize = 64;
pub const MAX_RECORDS: usize = 4096;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ledger<Q, P, R> {
    format: Format,
    /// The settled ones in the order they settled.
    runs: Vec<Run<Q, P>>,
    records: Records<R>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Format {
    #[serde(rename = "1")]
    First,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Run<Q, P> {
    id: RunId,
    request: Q,
    step: Step<P>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Step<P> {
    /// Recorded before the first attempt at its effect.
    Planned {
        plan: P,
        left_to_caller: bool,
    },
    Settled(Outcome),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Done,
    Rejected(String),
}

/// What a ledger says of a run a caller asks for.
#[derive(Debug, PartialEq)]
pub enum Known<P> {
    New,
    /// An earlier attempt may have taken effect.
    Interrupted(P),
    Settled(Outcome),
}

impl<Q, P, R> Default for Ledger<Q, P, R> {
    fn default() -> Self {
        Self {
            format: Format::First,
            runs: Vec::new(),
            records: BTreeMap::new(),
        }
    }
}

impl<Q: PartialEq, P: Clone, R> Ledger<Q, P, R> {
    /// Refuses an ID that names another run, so a retry never becomes
    /// another effect.
    pub fn known(&self, id: &RunId, request: &Q) -> Result<Known<P>, String> {
        let Some(run) = self.runs.iter().find(|run| run.id == *id) else {
            return match self.records.contains_key(id) {
                true => Err(format!("run {id} already made something")),
                false => Ok(Known::New),
            };
        };
        if run.request != *request {
            return Err(format!("run {id} asked for something else"));
        }
        Ok(match &run.step {
            Step::Planned { plan, .. } => Known::Interrupted(plan.clone()),
            Step::Settled(outcome) => Known::Settled(outcome.clone()),
        })
    }

    pub fn has_room_for_record(&self) -> bool {
        self.records.len() < MAX_RECORDS
    }

    /// Record a new run before its effect.
    pub fn plan(&mut self, id: RunId, request: Q, plan: P) -> Result<(), String> {
        let interrupted = |run: &&Run<Q, P>| matches!(run.step, Step::Planned { .. });
        if self.runs.iter().filter(interrupted).count() >= MAX_INTERRUPTED {
            return Err("too many runs wait for another attempt".to_owned());
        }
        let step = Step::Planned {
            plan,
            left_to_caller: false,
        };
        self.runs.push(Run { id, request, step });
        Ok(())
    }

    /// Record that a planned run ended, with what it left.
    pub fn settle(&mut self, id: &RunId, ended: Result<Change<R>, String>) -> Outcome {
        let outcome = match ended {
            Ok(change) => {
                match change {
                    Change::Made(record) => drop(self.records.insert(id.clone(), record)),
                    Change::Retired(record) => drop(self.records.remove(&record)),
                }
                Outcome::Done
            }
            Err(why) => Outcome::Rejected(why),
        };
        if let Some(index) = self.runs.iter().position(|run| run.id == *id) {
            let mut run = self.runs.remove(index);
            run.step = Step::Settled(outcome.clone());
            self.runs.push(run);
        }
        self.forget_old_runs();
        outcome
    }

    /// The interrupted runs the service may still attempt by itself.
    pub fn recoverable(&self) -> Vec<RunId> {
        let recoverable = |run: &&Run<Q, P>| match run.step {
            Step::Planned { left_to_caller, .. } => !left_to_caller,
            Step::Settled(_) => false,
        };
        let runs = self.runs.iter().filter(recoverable);
        runs.map(|run| run.id.clone()).collect()
    }

    /// The plan of a recoverable run. From now on the ledger leaves the run to
    /// its caller, so one that crashes the service cannot crash every later
    /// one.
    pub fn recover(&mut self, id: &RunId) -> Option<P> {
        let run = self.runs.iter_mut().find(|run| run.id == *id)?;
        match &mut run.step {
            Step::Planned {
                plan,
                left_to_caller: left @ false,
            } => {
                *left = true;
                Some(plan.clone())
            }
            _ => None,
        }
    }

    pub fn records(&self) -> &Records<R> {
        &self.records
    }

    fn forget_old_runs(&mut self) {
        let settled = |run: &Run<Q, P>| matches!(run.step, Step::Settled(_));
        let count = self.runs.iter().filter(|run| settled(run)).count();
        let mut surplus = count.saturating_sub(REMEMBERED);
        self.runs.retain(|run| {
            let forget = surplus > 0 && settled(run);
            surplus -= usize::from(forget);
            !forget
        });
    }
}

#[cfg(test)]
mod tests;
