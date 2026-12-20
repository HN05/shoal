use shoal_protocol::triggers::{RunOutcome, TriggerRun};

use super::{HISTORY, Started};

fn launched(run: &TriggerRun) -> Option<Started> {
    if run.outcome != RunOutcome::Started {
        return None;
    }
    Started::of(run.space_id.clone(), run.queue_entry.clone())
}

pub fn last_started(runs: &[(i64, TriggerRun)]) -> Option<(i64, Started)> {
    (runs.iter()).find_map(|(id, run)| Some((*id, launched(run)?)))
}

/// Keeps the runs that wait to launch or launch, and the last that started
/// something, which overlap reads.
pub fn pruned(runs: &[(i64, TriggerRun)]) -> Vec<i64> {
    let kept_started = last_started(runs).map(|(id, _)| id);
    (runs.iter())
        .skip(usize::try_from(HISTORY).unwrap_or(usize::MAX))
        .filter(|(id, run)| !unsettled(run) && Some(*id) != kept_started)
        .map(|(id, _)| *id)
        .collect()
}

fn unsettled(run: &TriggerRun) -> bool {
    matches!(run.outcome, RunOutcome::Queued | RunOutcome::Launching)
}

#[cfg(test)]
mod tests;
