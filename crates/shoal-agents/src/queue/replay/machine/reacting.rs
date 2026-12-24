use std::time::Duration;

use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::time::UnixTime;
use shoal_schedule::feedback::{Before, stall};

use super::{Machine, Resume, State, Work};
use crate::queue::dispatch::PAUSE_LIMIT;

/// A pause or stop decided for running work, and when it takes effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Leaving {
    due: UnixTime,
    pub(super) how: Leave,
}

/// Tokens to withhold from running work or return to it, and when that takes
/// effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TokensDue {
    pub(super) due: UnixTime,
    pub(super) withheld: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Leave {
    /// Pause it and move to swap what the pause frees.
    Pause,
    /// Pause it and move to swap what its `to_swap` asks for.
    Freeze,
    StopForProtection,
}

impl Work {
    /// Wait since `now` to run again from the start, remembering the most it
    /// held.
    pub(super) fn start_over(&mut self, now: UnixTime) {
        let held = self.most_held().max(self.before.held().unwrap_or(0));
        self.before = Before::Stopped { held };
        self.state = State::queued(now);
        self.followed = None;
        self.swapped = 0;
        self.to_swap = 0;
        self.leaving = None;
        self.withheld = None;
        self.tokens_due = None;
        self.idle_for = Duration::ZERO;
    }

    /// How many jobs share the pace and memory it recorded, one of which
    /// runs while its tokens are withheld.
    pub(super) fn withheld_jobs(&self) -> u32 {
        match self.withheld {
            Some(_) => self.jobs(),
            None => 1,
        }
    }

    /// Withhold or return its tokens where that is due at `now`.
    fn settle_tokens(&mut self, now: UnixTime) {
        let Some(tokens) = self.tokens_due.filter(|tokens| tokens.due <= now) else {
            return;
        };
        self.tokens_due = None;
        self.withheld = tokens.withheld.then(|| self.holds());
    }

    /// Whether it is paused for longer than the daemon lets a pause last.
    pub(super) fn paused_too_long(&self, now: UnixTime) -> bool {
        match self.state {
            State::Waiting {
                since,
                resumes: Some(Resume::Paused(_)),
            } => since + PAUSE_LIMIT <= now,
            _ => false,
        }
    }

    /// The jobs it runs where it has come to, one where it takes no tokens.
    pub(super) fn jobs(&self) -> u32 {
        let curve = self.arrival.curve.as_ref();
        let jobs = (curve.zip(self.reached())).map(|(curve, reached)| curve.jobs_at(reached));
        jobs.unwrap_or(1)
    }

    /// The least it held so far.
    pub(super) fn least_held(&self) -> u64 {
        let curve = self.arrival.curve.as_ref();
        (curve.zip(self.reached()))
            .and_then(|(curve, reached)| curve.least_until(reached))
            .unwrap_or(self.arrival.peak)
    }

    pub(super) fn follow_idling(&mut self, step: Duration) {
        let used = (self.arrival.curve.as_ref())
            .zip(self.reached())
            .and_then(|(curve, reached)| curve.cpu_at(reached));
        let idles = matches!(self.state, State::Running { .. }) && used.is_some_and(stall::idle);
        self.idle_for = match idles {
            true => self.idle_for + step,
            false => Duration::ZERO,
        };
    }
}

impl Machine {
    /// Whether a pause or stop has yet to take effect.
    pub(super) fn leaving(&self) -> bool {
        self.work.iter().any(|work| work.leaving.is_some())
    }

    /// Have the running work at `index` leave as `how` says, once the
    /// machine reacts.
    pub(super) fn leave(&mut self, index: usize, how: Leave) {
        let due = self.now + self.reaction.delay;
        self.work[index].leaving = Some(Leaving { due, how });
        self.take_effect();
    }

    /// Have the work `id` leave, returning whether the machine has it.
    pub(super) fn leave_by_id(&mut self, id: &QueueEntryId, how: Leave) -> bool {
        let index = self.work.iter().position(|work| work.arrival.id == *id);
        index.inspect(|index| self.leave(*index, how)).is_some()
    }

    /// Carry out what is now due, dropping the pauses and stops whose work
    /// ended first.
    pub(super) fn take_effect(&mut self) {
        for index in 0..self.work.len() {
            let work = &mut self.work[index];
            work.settle_tokens(self.now);
            let Some(leaving) = work.leaving.filter(|leaving| leaving.due <= self.now) else {
                continue;
            };
            work.leaving = None;
            let (id, asked) = (work.arrival.id.clone(), work.to_swap);
            match leaving.how {
                Leave::Pause => self.pause(&id, u64::MAX),
                Leave::Freeze => self.pause(&id, asked),
                Leave::StopForProtection => self.stop_for_protection(index),
            }
        }
    }

    /// Move at most `bytes` of what the paused `id` holds to swap, as far as
    /// a pause frees it and swap has room beside what other paused work moves.
    pub(super) fn swap_out(&mut self, id: &QueueEntryId, bytes: u64) {
        let (instant, frees) = (self.reaction.paging.is_none(), self.reaction.pause_frees);
        let moving = (self.work.iter())
            .filter(|work| work.arrival.id != *id)
            .fold(0, |sum: u64, work| sum.saturating_add(work.to_swap));
        let room = (self.free_swap()).map_or(u64::MAX, |free| free.saturating_sub(moving));
        let Some(work) = self.find(id) else {
            return;
        };
        let most = (work.holds() as f64 * frees) as u64;
        let moves = most.saturating_sub(work.swapped).min(bytes).min(room);
        match instant {
            true => (work.swapped, work.to_swap) = (work.swapped + moves, 0),
            false => work.to_swap = moves,
        }
    }

    /// Move pages between RAM and swap over `step`: those running work needs
    /// back first, then those of paused work.
    pub(super) fn move_pages(&mut self, step: Duration) {
        let Some(rate) = self.reaction.paging else {
            return;
        };
        let mut left = rate.saturating_mul(step.as_secs());
        for work in &mut self.work {
            if matches!(work.state, State::Running { .. }) {
                let back = work.swapped.min(left);
                work.swapped -= back;
                left -= back;
            }
        }
        let mut free = self.free_swap().unwrap_or(u64::MAX);
        for work in self.work.iter_mut().filter(|work| work.paused()) {
            let moved = work.to_swap.min(left).min(free);
            work.swapped += moved;
            work.to_swap -= moved;
            left -= moved;
            free -= moved;
            if free == 0 {
                work.to_swap = 0;
            }
        }
    }
}
