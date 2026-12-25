use std::time::{Duration, Instant};

use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::runs::CommandKey;

use super::{AgentQueue, MeasuredKind, OneShot, OneShotWork, oneshot_id, oneshot_number};

const LONG_RUN_FACTOR: u32 = 3;

/// So a short command's slow run alerts nobody.
const LONG_RUN_LEAST_OVER: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LongRun {
    pub id: QueueEntryId,
    pub space: SpaceId,
    pub command: CommandKey,
    pub active: Duration,
    pub expected: Duration,
}

fn runs_long(active: Duration, expected: Duration) -> bool {
    active >= expected.saturating_mul(LONG_RUN_FACTOR)
        && active >= expected.saturating_add(LONG_RUN_LEAST_OVER)
}

impl AgentQueue {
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

    pub fn give_back_long_run(&self, id: &QueueEntryId) {
        let mut oneshots = self.oneshots.lock().unwrap();
        let run = oneshot_number(id).and_then(|number| oneshots.runs.get_mut(&number));
        if let Some(run) = run {
            run.long_run_reported = false;
        }
    }
}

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
