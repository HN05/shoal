//! The running commands far past their expected duration, which their
//! space's agent hears of once. `docs/design/queue.md` gives the rule under
//! Commands that run long.
use std::time::{Duration, Instant};

use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::runs::CommandKey;

use super::{AgentQueue, MeasuredKind, OneShot, OneShotWork, oneshot_id, oneshot_number};

/// How many times its expected duration a command runs before it runs long.
const LONG_RUN_FACTOR: u32 = 3;

/// How far past its expected duration a command at least runs before it
/// runs long, so a short command's slow run alerts nobody.
const LONG_RUN_LEAST_OVER: Duration = Duration::from_secs(5 * 60);

/// A running command far past its expected duration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LongRun {
    pub id: QueueEntryId,
    /// The space whose work it serves.
    pub space: SpaceId,
    pub command: CommandKey,
    /// How long it has run of its own time, its pauses left out.
    pub active: Duration,
    pub expected: Duration,
}

/// Whether a command that has run `active` of its own time runs long
/// against its `expected` duration.
fn runs_long(active: Duration, expected: Duration) -> bool {
    active >= expected.saturating_mul(LONG_RUN_FACTOR)
        && active >= expected.saturating_add(LONG_RUN_LEAST_OVER)
}

impl AgentQueue {
    /// The running commands that run long at `now` and that their space's
    /// agent has not heard of, each marked as heard of.
    pub fn take_long_runs(&self, now: Instant) -> Vec<LongRun> {
        let mut oneshots = self.oneshots.lock().unwrap();
        (oneshots.runs.iter_mut())
            .filter(|(_, run)| !run.long_run_reported)
            .filter_map(|(number, run)| {
                let long = long_run(oneshot_id(*number), run, now)?;
                run.long_run_reported = true;
                Some(long)
            })
            .collect()
    }

    /// Let the next sweep take the long run `id` again, since its alert was
    /// not delivered.
    pub fn give_back_long_run(&self, id: &QueueEntryId) {
        let mut oneshots = self.oneshots.lock().unwrap();
        let run = oneshot_number(id).and_then(|number| oneshots.runs.get_mut(&number));
        if let Some(run) = run {
            run.long_run_reported = false;
        }
    }
}

/// `run`, by its queue ID `id`, as a long run at `now`, where it is a
/// command of a space with an expected duration that runs long.
fn long_run(id: QueueEntryId, run: &OneShot, now: Instant) -> Option<LongRun> {
    let OneShotWork::Measured(measured) = &run.work else {
        return None;
    };
    let MeasuredKind::Command(command) = &measured.kind else {
        return None;
    };
    let space = &run.serving.as_ref()?.space;
    let expected = measured.estimate?.runs_for()?;
    let active = run.active_at(now)?;
    runs_long(active, expected).then(|| LongRun {
        id,
        space: space.clone(),
        command: command.clone(),
        active,
        expected,
    })
}

#[cfg(test)]
mod tests;
