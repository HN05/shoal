//! What a trigger's history keeps and which of its runs it names, decided
//! over its runs, newest first.
use shoal_protocol::triggers::{RunOutcome, TriggerRun};

use super::{HISTORY, Started};

/// What `run` launched, when it started something.
fn launched(run: &TriggerRun) -> Option<Started> {
    if run.outcome != RunOutcome::Started {
        return None;
    }
    Started::of(run.space_id.clone(), run.queue_entry.clone())
}

/// The newest of `runs` that started something, by its ID, with what it
/// launched.
pub fn last_started(runs: &[(i64, TriggerRun)]) -> Option<(i64, Started)> {
    (runs.iter()).find_map(|(id, run)| Some((*id, launched(run)?)))
}

/// The runs to drop: those beyond the newest [`HISTORY`], but the queued
/// runs and the last that started something, which overlap reads.
pub fn pruned(runs: &[(i64, TriggerRun)]) -> Vec<i64> {
    let kept_started = last_started(runs).map(|(id, _)| id);
    (runs.iter())
        .skip(usize::try_from(HISTORY).unwrap_or(usize::MAX))
        .filter(|(id, run)| run.outcome != RunOutcome::Queued && Some(*id) != kept_started)
        .map(|(id, _)| *id)
        .collect()
}

#[cfg(test)]
mod tests;
