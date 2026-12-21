use shoal_ids::{execution_ids::ExecutionId, queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_schedule::{
    scheduler::Scheduler,
    stopping::{self, Stop},
};

use super::{Machine, Resume, State, Work};
use crate::overload::stops::{Holdings, frees};
use crate::queue::replay::estimator::Ended;
use crate::queue::waits::WaitKind;

impl Machine {
    /// Stop one piece of work, as protection does, while the running work
    /// holds more than memory's critical level.
    pub(super) fn protect(&mut self, scheduler: &dyn Scheduler) {
        if self.in_use() <= self.memory.critical {
            return;
        }
        if let Some(index) = self.protection_target(scheduler) {
            self.stop_for_protection(index);
        }
    }

    /// Kill the CI job, command or seed build that holds the most, as the
    /// kernel's OOM killer does once Shoal's scores put runs first, while
    /// the running work holds more than the machine's memory. The run
    /// waits again to run from its start.
    pub(super) fn kill_out_of_memory(&mut self) {
        if self.memory.oom.is_none_or(|oom| self.in_use() <= oom) {
            return;
        }
        let largest = (self.work.iter().enumerate())
            .filter(|(_, work)| {
                work.arrival.is_run() && matches!(work.state, State::Running { .. })
            })
            .max_by_key(|(_, work)| work.holds())
            .map(|(index, _)| index);
        let Some(index) = largest else {
            return;
        };
        let now = self.now;
        let work = &mut self.work[index];
        let State::Running { since, .. } = work.state else {
            return;
        };
        let ended = Ended::OomKilled {
            held: work.most_held(),
        };
        let ran = (now, now.duration_since(since));
        (self.estimator).ended(&work.arrival, work.admitted_at(), ran, ended);
        work.state = State::queued(now);
        work.followed = None;
        self.tallies.oom_kills += 1;
    }

    /// The work protection stops next, as the daemon's stop for memory
    /// picks it: the newest running review, else the first entry of the
    /// stop order whose stop frees memory.
    fn protection_target(&self, scheduler: &dyn Scheduler) -> Option<usize> {
        if let Some(review) = self.newest_review() {
            return Some(review);
        }
        let order = scheduler.stop_order(&self.snapshot());
        let stop = (order.stops().iter()).find(|stop| frees(stop, self))?;
        self.stopped_by(stop)
    }

    /// The running review that started last.
    fn newest_review(&self) -> Option<usize> {
        (self.work.iter().enumerate())
            .filter(|(_, work)| work.arrival.kind == WaitKind::Review)
            .filter_map(|(index, work)| match work.state {
                State::Running { since, .. } => Some((since, index)),
                _ => None,
            })
            .max()
            .map(|(_, index)| index)
    }

    /// The running work `stop` names.
    fn stopped_by(&self, stop: &Stop) -> Option<usize> {
        let running = |index: &usize| matches!(self.work[*index].state, State::Running { .. });
        let mut found = (0..self.work.len()).filter(running);
        match &stop.work {
            stopping::Work::Job => found.find(|index| {
                let work = &self.work[*index];
                work.arrival.kind == WaitKind::Job && stop.space.as_ref() == Some(&work.job_space())
            }),
            stopping::Work::Run(id) => found.find(|index| self.work[*index].arrival.id == *id),
            stopping::Work::Agent { execution, .. } => {
                found.find(|index| self.work[*index].execution() == *execution)
            }
            stopping::Work::Demo(_) => None,
        }
    }

    /// Stop the running work at `index` for protection. A CI job, command,
    /// seed build or review runs again from its start once readings
    /// recover, and the stop counts towards its key's estimate as its
    /// lower bound. An agent takes up where it stopped, as the daemon
    /// restores it.
    fn stop_for_protection(&mut self, index: usize) {
        let now = self.now;
        let work = &mut self.work[index];
        let State::Running { since, left } = work.state else {
            return;
        };
        let restored = matches!(work.arrival.kind, WaitKind::Launch | WaitKind::Restore);
        let resumes = restored.then_some(Resume::Restored(left));
        let admitted_at = work.admitted_at();
        (self.tallies).protection_stop(&work.arrival, admitted_at);
        let ran = (now, now.duration_since(since));
        let ended = Ended::Protection {
            held: work.most_held(),
            shortfall: (work.followed.take()).and_then(|followed| followed.shortfall()),
        };
        (self.estimator).ended(&work.arrival, admitted_at, ran, ended);
        work.state = State::Waiting {
            since: now,
            resumes,
        };
        work.after_stop = true;
        work.estimate = self.estimator.estimate(&work.arrival);
        work.may_use = None;
    }
}

impl Holdings for Machine {
    fn run_using(&self, id: &QueueEntryId) -> Option<u64> {
        let work = self.work.iter().find(|work| work.arrival.id == *id)?;
        work.running_for(self.now)?;
        Some(work.holds())
    }

    /// What the work running in `space` holds.
    fn space_using(&self, space: &SpaceId) -> Option<u64> {
        let using = (self.work.iter())
            .filter(|work| work.arrival.space.as_ref() == Some(space))
            .filter(|work| work.running_for(self.now).is_some())
            .map(Work::holds)
            .fold(0, u64::saturating_add);
        Some(using)
    }

    /// Never: a replay runs no demos.
    fn demo_restarted(&self, _: &ExecutionId) -> bool {
        false
    }
}
