//! What follows a committed change of the agents' records, as values the
//! change's writer returns and [`Agents::follow_up`] runs after the commit.
//! See `docs/design/daemon.md#transactions`.
use shoal_daemon_base::signals::{Wake, Wakes};
use shoal_store::operations::OperationId;

use crate::Agents;
use shoal_ids::space_ids::SpaceId;

#[derive(Debug, PartialEq)]
pub(crate) enum Call {
    Settle(SpaceId),
}
use crate::restarts::answers::Answer;

/// The follow-ups of one or more changes.
#[must_use]
#[derive(Debug, Default, PartialEq)]
pub struct FollowUps {
    calls: Vec<Call>,
    wakes: Wakes,
    /// Wake the agent queue's dispatcher: a slot may have freed or a
    /// launch may go.
    queue: bool,
    /// Answer the requests for each restart, by its generation.
    answers: Vec<(OperationId, Answer)>,
}

impl FollowUps {
    pub(crate) fn call(call: Call) -> Self {
        Self {
            calls: vec![call],
            ..Self::default()
        }
    }

    pub(crate) fn settle(space: &SpaceId) -> Self {
        Self::call(Call::Settle(space.clone()))
    }

    pub fn wake(wake: Wake) -> Self {
        Self {
            wakes: wake.into(),
            ..Self::default()
        }
    }

    pub fn wake_queue() -> Self {
        Self {
            queue: true,
            ..Self::default()
        }
    }

    /// Answer the requests for the restart of `generation`.
    pub fn answer(generation: OperationId, answer: Answer) -> Self {
        Self {
            answers: vec![(generation, answer)],
            ..Self::default()
        }
    }

    /// `wake` when `changed`, else none.
    pub fn wake_if(changed: bool, wake: Wake) -> Self {
        match changed {
            true => Self::wake(wake),
            false => Self::default(),
        }
    }

    /// `self`'s follow-ups and `later`'s.
    pub fn and(self, later: Self) -> Self {
        let mut calls = self.calls;
        calls.extend(later.calls);
        let mut answers = self.answers;
        answers.extend(later.answers);
        Self {
            wakes: self.wakes | later.wakes,
            queue: self.queue || later.queue,
            answers,
            calls,
        }
    }
}

impl Agents {
    /// Runs `follow_ups` after the commit of the change that returned them.
    pub async fn follow_up(&self, daemon: &dyn crate::daemon::Daemon, follow_ups: FollowUps) {
        self.signals.wake(follow_ups.wakes);
        if follow_ups.queue {
            self.agent_queue.wake();
        }
        for (generation, answer) in &follow_ups.answers {
            self.restarts.answers.answer(*generation, answer);
        }
        for call in follow_ups.calls {
            match call {
                Call::Settle(space) => daemon.links().settle_agent(&space),
            }
        }
    }
}

#[cfg(test)]
mod tests;
