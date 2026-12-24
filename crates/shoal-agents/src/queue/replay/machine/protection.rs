use shoal_ids::{execution_ids::ExecutionId, queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_schedule::{
    feedback::Before,
    overrun::{Margin, Response},
    scheduler::Scheduler,
    stopping::{self, Stop},
};

use super::reacting::Leave;
use super::{Machine, Resume, State, Work};
use crate::overload::stops::{Holdings, frees, runs_in_turn};
use crate::queue::replay::estimator::Ended;
use crate::queue::waits::WaitKind;

impl Machine {
    /// Answer memory past its critical level as protection does: ride the
    /// overrun out while it may, else stop the newest running review, else
    /// pause or stop one piece of work from the stop order.
    pub(super) fn protect(&mut self, scheduler: &dyn Scheduler) {
        let overrun = self.follow_overrun();
        if self.in_use() <= self.memory.critical || overrun.riding || self.leaving() {
            return;
        }
        if let Some(review) = self.newest_review() {
            self.leave(review, Leave::StopForProtection);
            return;
        }
        self.answer_from_stop_order(scheduler, overrun.left);
    }

    /// Kill the CI job, command or seed build that holds the most, as the
    /// kernel's OOM killer does once Shoal's scores put runs first, while
    /// RAM and swap on disk are both full. The run waits again to run from
    /// its start.
    pub(super) fn kill_out_of_memory(&mut self) {
        if !self.swap_full() {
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
        let (ran, foreseen) = (work.ran, work.foreseen);
        work.start_over(now);
        if let Some(held) = work.before.held() {
            work.before = Before::Killed { held };
        }
        self.tallies.oom_kills += 1;
        self.tallies.lost(ran, foreseen);
        if let Some(learned) = &mut self.learned {
            learned.lost_work();
        }
    }

    /// Stop the first entry of the stop order whose stop frees memory, as
    /// the daemon's stop for memory does. Of the commands and seed builds
    /// of one band that follow one another in the order, the overrun
    /// decision picks which to pause or stop while memory runs past the
    /// plan, with `margin` left.
    fn answer_from_stop_order(&mut self, scheduler: &dyn Scheduler, margin: Margin) {
        let order = scheduler.stop_order(&self.snapshot());
        let freeing: Vec<&Stop> = (order.stops().iter())
            .filter(|stop| frees(stop, self))
            .collect();
        let mut next = 0;
        while let Some(stop) = freeing.get(next).copied() {
            if matches!(stop.work, stopping::Work::Run(_)) && self.over_plan() > 0 {
                let runs = runs_in_turn(&freeing[next..]);
                next += runs.len();
                if self.answer_with_runs(&runs, margin) {
                    return;
                }
                continue;
            }
            next += 1;
            if let Some(index) = self.stopped_by(stop) {
                self.leave(index, Leave::StopForProtection);
                return;
            }
        }
    }

    /// Pause or stop the one of the running commands and seed builds `runs`
    /// that the overrun decision chooses, returning whether one paused or
    /// stopped, with `margin` left.
    fn answer_with_runs(&mut self, runs: &[QueueEntryId], margin: Margin) -> bool {
        match self.choose_among(runs, margin) {
            Response::Pause(id) => self.leave_by_id(&id, Leave::Pause),
            Response::Stop(id) => self.leave_by_id(&id, Leave::StopForProtection),
            Response::RideOut | Response::Nothing => false,
        }
    }

    /// The running review that started last.
    pub(super) fn newest_review(&self) -> Option<usize> {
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
    pub(super) fn stopped_by(&self, stop: &Stop) -> Option<usize> {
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

    /// Stop the running or paused work at `index` for protection. A CI job, command,
    /// seed build or review runs again from its start once readings
    /// recover, and the stop counts towards its key's estimate as its
    /// lower bound. An agent takes up where it stopped, as the daemon
    /// restores it.
    pub(super) fn stop_for_protection(&mut self, index: usize) {
        let now = self.now;
        let work = &mut self.work[index];
        let (ran, left) = match work.state {
            State::Running { since, left } => (now.duration_since(since), left),
            State::Waiting {
                resumes: Some(Resume::Paused(left)),
                ..
            } => (work.ran, Some(left)),
            State::Waiting { .. } | State::Done { .. } | State::TooLarge => return,
        };
        let restored = matches!(work.arrival.kind, WaitKind::Launch | WaitKind::Restore);
        let resumes = restored.then_some(Resume::Restored(left));
        let admitted_at = work.admitted_at();
        (self.tallies).protection_stop(&work.arrival, admitted_at);
        let ended = Ended::Protection {
            held: work.most_held(),
            shortfall: (work.followed.take()).and_then(|followed| followed.shortfall()),
        };
        (self.estimator).ended(&work.arrival, admitted_at, (now, ran), ended);
        if !restored {
            self.tallies.lost(work.ran, work.foreseen);
            work.start_over(now);
        }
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
