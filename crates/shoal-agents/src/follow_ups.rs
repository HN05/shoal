//! What follows a committed change of the agents' records, as values the
//! change's writer returns and [`Agents::follow_up`] runs after the commit.
//! See `docs/design/daemon.md#transactions`.
use shoal_daemon_base::signals::{Wake, Wakes};

use crate::Agents;

/// The follow-ups of one or more changes.
#[must_use]
#[derive(Debug, Default, PartialEq)]
pub struct FollowUps {
    wakes: Wakes,
    /// Wake the agent queue's dispatcher: a slot may have freed or a
    /// launch may go.
    queue: bool,
}

impl FollowUps {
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

    /// `wake` when `changed`, else none.
    pub fn wake_if(changed: bool, wake: Wake) -> Self {
        match changed {
            true => Self::wake(wake),
            false => Self::default(),
        }
    }

    /// `self`'s follow-ups and `later`'s.
    pub fn and(self, later: Self) -> Self {
        Self {
            wakes: self.wakes | later.wakes,
            queue: self.queue || later.queue,
        }
    }
}

impl Agents {
    /// Runs `follow_ups` after the commit of the change that returned them.
    pub fn follow_up(&self, follow_ups: FollowUps) {
        self.signals.wake(follow_ups.wakes);
        if follow_ups.queue {
            self.agent_queue.wake();
        }
    }
}
