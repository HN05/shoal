use std::collections::HashMap;
use std::time::{Duration, Instant};

use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::runs::CommandKey;

use super::{AgentQueue, Arrival, MeasuredKind, OneShot, OneShotWork, RunProcesses, Serving};

/// After the queue entry its work's `serving` names, at its `arrival` among the
/// one-shot requests.
#[derive(Clone)]
pub struct Place {
    pub serving: Serving,
    pub arrival: Arrival,
}

/// A wrapper asks again as soon as the daemon recorded its stopped run's end.
const KEPT_FOR: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub(super) struct KeptArrivals(HashMap<ExecutionId, Kept>);

struct Kept {
    command: CommandKey,
    place: Place,
    ended: Instant,
}

impl KeptArrivals {
    pub(super) fn keep(&mut self, run: &OneShot, now: Instant) {
        self.0
            .retain(|_, kept| now.duration_since(kept.ended) < KEPT_FOR);
        if let Some(ran) = CommandRun::of(run) {
            let kept = Kept {
                command: ran.command.clone(),
                place: ran.place(),
                ended: now,
            };
            self.0.insert(ran.execution.clone(), kept);
        }
    }

    fn take(
        &mut self,
        execution: &ExecutionId,
        (space, command): (&SpaceId, &CommandKey),
        now: Instant,
    ) -> Option<Place> {
        let kept = self.0.get(execution)?;
        if now.duration_since(kept.ended) >= KEPT_FOR {
            self.0.remove(execution);
            return None;
        }
        if kept.command != *command || kept.place.serving.space != *space {
            return None;
        }
        self.0.remove(execution).map(|kept| kept.place)
    }
}

struct CommandRun<'a> {
    execution: &'a ExecutionId,
    command: &'a CommandKey,
    serving: &'a Serving,
    arrival: Arrival,
}

impl<'a> CommandRun<'a> {
    fn of(run: &'a OneShot) -> Option<Self> {
        let OneShotWork::Measured(measured) = &run.work else {
            return None;
        };
        let MeasuredKind::Command(command) = &measured.kind else {
            return None;
        };
        let Some(RunProcesses::Execution(execution)) = &run.processes else {
            return None;
        };
        Some(Self {
            execution,
            command,
            serving: run.serving.as_ref()?,
            arrival: run.arrival,
        })
    }

    fn place(&self) -> Place {
        Place {
            serving: self.serving.clone(),
            arrival: self.arrival,
        }
    }

    fn is(&self, execution: &ExecutionId, space: &SpaceId, command: &CommandKey) -> bool {
        self.execution == execution && self.command == command && self.serving.space == *space
    }
}

impl AgentQueue {
    /// `None` where the daemon no longer knows that run. Its admission may not
    /// have ended yet.
    pub fn place_of(
        &self,
        stopped: &ExecutionId,
        space: &SpaceId,
        command: &CommandKey,
    ) -> Option<Place> {
        let mut oneshots = self.oneshots.lock().unwrap();
        let ending = (oneshots.runs.values())
            .filter_map(CommandRun::of)
            .find(|run| run.is(stopped, space, command))
            .map(|run| run.place());
        let ran = (space, command);
        ending.or_else(|| oneshots.arrivals.take(stopped, ran, Instant::now()))
    }
}

#[cfg(test)]
mod tests;
