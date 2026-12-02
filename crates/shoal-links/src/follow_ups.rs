//! What follows a committed change of the links' records, as values the
//! change's writer returns and [`Links::follow_up`] runs after the commit.
//! See `docs/design/daemon.md#transactions`.
use shoal_daemon_base::signals::{Wake, Wakes};

use crate::Links;

/// The follow-ups of one or more changes.
#[must_use]
#[derive(Debug, Default, PartialEq)]
pub struct FollowUps {
    wakes: Wakes,
}

impl FollowUps {
    pub fn wake(wake: Wake) -> Self {
        Self { wakes: wake.into() }
    }

    /// [`Self::wake`] when `woken`, else nothing.
    pub fn wake_if(woken: bool, wake: Wake) -> Self {
        match woken {
            true => Self::wake(wake),
            false => Self::default(),
        }
    }

    /// `self`'s follow-ups and `later`'s.
    pub fn and(self, later: Self) -> Self {
        Self {
            wakes: self.wakes | later.wakes,
        }
    }
}

impl Links {
    /// Runs `follow_ups` after the commit of the change that returned them.
    pub fn follow_up(&self, follow_ups: FollowUps) {
        self.signals.wake(follow_ups.wakes);
    }
}
